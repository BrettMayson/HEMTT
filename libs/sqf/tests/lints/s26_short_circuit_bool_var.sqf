private _test1 = false;
private _test2 = true;

if (_test1 && alive player) then { };
if (_test1 && _test2) then { };
if (_test1 && {call x; _test2}) then { };
if (_test1 && {_test2}) then { };

if (!isNil "someVar" && {somevar}) then {}; // ignore

// comparisons of simple values, all reported
if (_test1 && {_a isEqualTo _b}) then { };
if (_test1 && {_a isNotEqualTo "text"}) then { };
if (_test1 && {_a == _b}) then { };
if (_test1 && {_a != 5}) then { };
if (_test1 && {_a > 5}) then { };
if (_test1 && {_a < _b}) then { };
if (_test1 && {_a >= 5}) then { };
if (_test1 && {_a <= _b}) then { };
if (_test1 || {_a isEqualTo _b}) then { };
if (_test1 && {_a isEqualRef _b}) then { };
if (_test1 && {_a isNotEqualRef _b}) then { };
if (_test1 && {_a isEqualType _b}) then { };

// the short circuit is guarding a command, ignore
if (count _array > 0 && {_array select 0 isEqualTo "x"}) then { };
if (!isNull _obj && {getPosATL _obj isEqualTo []}) then { };
if (_test1 && {alive player isEqualTo true}) then { };

// not a comparison, ignore
if (_test1 && {_a + _b}) then { };
if (_test1 && {_a isKindOf "Man"}) then { };

// Handle `isNil and/or` short circuit protection
if (isNil "_isEngineer" || {_isEngineer isNotEqualTo true}) exitWith {};
if (isNil "_isEngineer" || {_isEngineer}) exitWith {};
if (!isNil "_isEngineer" && {_isEngineer}) exitWith {};
if (!isNil "_isEngineer" && {_isEngineer == 55}) exitWith {};

if (a && isNil "_depth1" || {_depth1 isNotEqualTo true}) exitWith {};
if (a && b && c && d && isNil "_depth4" || {_depth4 != 1}) exitWith {};

if ((isNil "_aaa" || {isNil "_bbb"}) && {_bbb}) then { }; // skipped
if ((isNil "_aaa" || {isNil "_bbb"}) && {_ccc}) then { }; // linted because vars are different

// type guards: using a value of the wrong type as a bool or in == < etc. errors, so the short circuit is load bearing
if (!(_x isEqualType 0) || {_x > 5}) then { }; // ignored, no command does this without erroring
if (_x isEqualType true && {_x}) then { }; // ignored
if (_x isEqualType "" && {_x == "abc"}) then { }; // ignored, isEqualTo is case-sensitive
if (_x isEqualType "" && {_x != _y}) then { }; // ignored, _y could contain letters
if (_x isEqualType "" && {_x != ""}) then { }; // linted, suggests isNotEqualTo
if (typeName _x == "STRING" && { "123" == _x; }) then { }; // linted, suggests isEqualTo
if (!(_x isEqualType 0) || {_x != -1}) then { }; // ignored, -1 is a command and a number
if (!(_x isEqualType 0) || {_x != 1}) then { }; // linted, suggests isNotEqualTo
if (_y isEqualType "" && {_x != ""}) then { }; // linted, the guard is on a different variable
if (_x isEqualTypeAny [0, ""] && {_x isNotEqualTo 0}) then { }; // linted, isNotEqualTo never errors
if (_x isEqualType 0 && {_x isEqualTo 5}) then { }; // linted, isEqualTo never errors
if (_a && _x isEqualType "" && {_x != ""}) then { }; // linted, keeps _a
if ((_x isEqualType "") && {_x != ""}) then { }; // linted, with the parentheses
if (!(_x isEqualType "") || {_x == ""}) then { }; // linted, keeps the type check, isEqualTo is false for other types
if (_x isEqualType "" && _a && {_x != ""}) then { }; // linted, keeps the type check, it isn't next to the block
if (_x isEqualTypeAny ["", []] && {_x != ""}) then { }; // linted, keeps the type check
if ("é" != _a && _x isEqualType "" && {_x != ""}) then { }; // linted, spans count characters
