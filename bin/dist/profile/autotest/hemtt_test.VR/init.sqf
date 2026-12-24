// HEMTT test runner, used by `hemtt test`
//
// HEMTT sends the test files to load, each file registers its tests with `hemtt_fnc_test`.
// HEMTT then asks for each test to be run, one at a time, in its own scheduled script.
// Assertions report failures to HEMTT with the call stack, so it can point at the failing line.

// file => (name => [code, timeout])
hemtt_test_files = createHashMap;
// tests registered by the file currently being loaded, nil when not loading
hemtt_test_loading = nil;

hemtt_test_fnc_log = {
    params ["_level", "_message"];
    "hemtt_comm" callExtension ["log", [_level, _message]];
};

// Format a local variable of the caller by name, `[_value]` would error when it is nil
hemtt_test_fnc_str = {
    params ["_name"];
    if (isNil _name) then { "nil" } else { str (call compile _name) }
};

// Report a failed assertion, Arma attaches the call stack
hemtt_test_fnc_fail = {
    params ["_kind", "_message", "_left", "_right"];
    "hemtt_comm" callExtension ["test:fail", [_kind, _message, _left, _right]];
};

/*
 * Register a test, call from a test file
 *
 * Arguments:
 * 0: Name <STRING>
 * 1: Code <CODE>
 * 2: Timeout in seconds, defaults to `hemtt test --timeout` <NUMBER> (default: -1)
 *
 * Example:
 * ["adds numbers", {
 *     [1 + 1, 2] call hemtt_fnc_assertEq;
 * }] call hemtt_fnc_test;
 */
hemtt_fnc_test = {
    params [["_name", "", [""]], ["_code", {}, [{}]], ["_timeout", -1, [0]]];
    if (isNil "hemtt_test_loading") exitWith {
        ["warn", format ["hemtt_fnc_test called outside of a test file: %1", _name]] call hemtt_test_fnc_log;
    };
    if (_name isEqualTo "") exitWith {
        ["warn", "hemtt_fnc_test called without a name"] call hemtt_test_fnc_log;
    };
    hemtt_test_loading pushBack [_name, _code, _timeout];
};

/*
 * Assert that a condition is true
 *
 * Arguments:
 * 0: Condition <BOOL>
 * 1: Message <STRING> (default: "")
 */
hemtt_fnc_assert = {
    scopeName "hemtt_assert";
    params ["_condition", ["_message", "", [""]]];
    if (!isNil "_condition" && {_condition isEqualTo true}) exitWith {};
    ["assert", _message, ["_condition"] call hemtt_test_fnc_str, ""] call hemtt_test_fnc_fail;
    if (!isNil "_hemtt_test_running") then { breakOut "hemtt_test" };
};

/*
 * Assert that two values are equal, compared with `isEqualTo`
 *
 * Arguments:
 * 0: Left (actual) <ANY>
 * 1: Right (expected) <ANY>
 * 2: Message <STRING> (default: "")
 */
hemtt_fnc_assertEq = {
    scopeName "hemtt_assert";
    params ["_left", "_right", ["_message", "", [""]]];
    if (isNil "_left" && {isNil "_right"}) exitWith {};
    if (!isNil "_left" && {!isNil "_right"} && {_left isEqualTo _right}) exitWith {};
    ["assertEq", _message, ["_left"] call hemtt_test_fnc_str, ["_right"] call hemtt_test_fnc_str] call hemtt_test_fnc_fail;
    if (!isNil "_hemtt_test_running") then { breakOut "hemtt_test" };
};

/*
 * Assert that two values are not equal, compared with `isEqualTo`
 *
 * Arguments:
 * 0: Left (actual) <ANY>
 * 1: Right <ANY>
 * 2: Message <STRING> (default: "")
 */
hemtt_fnc_assertNotEq = {
    scopeName "hemtt_assert";
    params ["_left", "_right", ["_message", "", [""]]];
    private _equal = (isNil "_left" && {isNil "_right"})
        || {!isNil "_left" && {!isNil "_right"} && {_left isEqualTo _right}};
    if (!_equal) exitWith {};
    ["assertNotEq", _message, ["_left"] call hemtt_test_fnc_str, ["_right"] call hemtt_test_fnc_str] call hemtt_test_fnc_fail;
    if (!isNil "_hemtt_test_running") then { breakOut "hemtt_test" };
};

/*
 * Fail the test
 *
 * Arguments:
 * 0: Message <STRING> (default: "")
 */
hemtt_fnc_fail = {
    scopeName "hemtt_assert";
    params [["_message", "", [""]]];
    ["fail", _message, "", ""] call hemtt_test_fnc_fail;
    if (!isNil "_hemtt_test_running") then { breakOut "hemtt_test" };
};

hemtt_test_fnc_load = {
    params ["_file"];
    if !(fileExists _file) exitWith {
        "hemtt_comm" callExtension ["test:load_failed", [_file, "file not found"]];
    };
    hemtt_test_loading = [];
    // In its own script, a script error ends the script it happens in, and the loader
    // must still report the tests that registered before it
    private _handle = [_file] spawn {
        [] call compileScript [_this select 0];
    };
    waitUntil { scriptDone _handle };
    private _tests = createHashMap;
    private _names = [];
    {
        _x params ["_name", "_code", "_timeout"];
        if (_name in _tests) then {
            ["warn", format ["duplicate test `%1` in %2, only the first is used", _name, _file]] call hemtt_test_fnc_log;
        } else {
            _tests set [_name, [_code, _timeout]];
            _names pushBack _name;
        };
    } forEach hemtt_test_loading;
    hemtt_test_loading = nil;
    hemtt_test_files set [_file, _tests];
    "hemtt_comm" callExtension ["test:loaded", [_file, _names]];
};

// Report which markers of `hemtt test --coverage` were reached, their variables are set by
// the compiled SQF. Sent as if it was a file, with the ids as the names of its tests.
hemtt_test_fnc_coverage = {
    params ["_count"];
    private _parts = [];
    private _reached = [];
    for "_id" from 0 to (_count - 1) do {
        // `str` would round large numbers
        private _name = _id toFixed 0;
        if (!isNil { uiNamespace getVariable ("hemtt_cov_" + _name) }) then {
            _reached pushBack _name;
        };
        if (count _reached >= 1000) then {
            _parts pushBack (_reached joinString ",");
            _reached = [];
        };
    };
    _parts pushBack (_reached joinString ",");
    "hemtt_comm" callExtension ["test:loaded", ["hemtt_coverage", _parts]];
};

hemtt_test_fnc_run = {
    params ["_file", "_name", "_defaultTimeout"];
    private _test = (hemtt_test_files getOrDefault [_file, createHashMap]) get _name;
    if (isNil "_test") exitWith {
        ["fail", format ["test `%1` was not loaded from %2", _name, _file], "", ""] call hemtt_test_fnc_fail;
        "hemtt_comm" callExtension ["test:finished", [_file, _name, false]];
    };
    _test params ["_code", "_timeout"];
    if (_timeout <= 0) then { _timeout = _defaultTimeout };
    "hemtt_comm" callExtension ["test:started", [_file, _name, _timeout]];
    private _handle = [_code] spawn {
        scopeName "hemtt_test";
        // Assertions only break out of the test when they can see this variable,
        // they can not break out of scripts the test spawns
        private _hemtt_test_running = true;
        [] call (_this select 0);
    };
    private _deadline = diag_tickTime + _timeout;
    waitUntil { scriptDone _handle || {diag_tickTime > _deadline} };
    private _timedOut = !scriptDone _handle;
    if (_timedOut) then { terminate _handle };
    "hemtt_comm" callExtension ["test:finished", [_file, _name, _timedOut]];
};

addMissionEventHandler ["ScriptError", {
    params [["_errorText", ""], ["_sourceFile", ""], ["_lineNumber", 0], ["_errorPos", 0], ["_content", ""]];
    private _snippet = ((_content select [_errorPos, 300]) splitString toString [10, 13]) param [0, ""];
    "hemtt_comm" callExtension ["test:script_error", [_errorText, _sourceFile, _lineNumber, _snippet]];
}];

addMissionEventHandler ["ExtensionCallback", {
    params ["_name", "_function", "_data"];
    if (_name isNotEqualTo "hemtt_test") exitWith {};
    switch (_function) do {
        case "load": {
            (_data splitString ":") params ["_file", "_markers"];
            if (_file isEqualTo "hemtt_coverage") then {
                [parseNumber _markers] spawn hemtt_test_fnc_coverage;
            } else {
                [_data] spawn hemtt_test_fnc_load;
            };
        };
        case "run": { (parseSimpleArray _data) spawn hemtt_test_fnc_run; };
        default {
            ["error", format ["unknown test function: %1", _function]] call hemtt_test_fnc_log;
        };
    };
}];

// Heartbeat, so HEMTT can tell a frozen Arma from a slow test.
// Unscheduled, it keeps beating while a test's scheduled script is busy.
hemtt_test_lastAlive = -1;
addMissionEventHandler ["EachFrame", {
    if (diag_tickTime - hemtt_test_lastAlive < 1) exitWith {};
    hemtt_test_lastAlive = diag_tickTime;
    "hemtt_comm" callExtension ["test:alive", []];
}];

"hemtt_comm" callExtension ["test:ready", []];
