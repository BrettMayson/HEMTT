["adds", {
    [1 + 1, 2] call hemtt_fnc_assertEq;
}] call hemtt_fnc_test;

["fails", {
    private _value = 1 - 1;
    [_value, 2, "subtraction"] call hemtt_fnc_assertEq;
}] call hemtt_fnc_test;

["errors", {
    private _value = 1;
    _value = _value + "one";
}] call hemtt_fnc_test;

["skipped thing", {
    call hemtt_fnc_fail;
}] call hemtt_fnc_test;
