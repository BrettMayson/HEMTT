// Code that runs later can't see this scope's locals
private _hint = { systemChat _this };
["event", { "hi" call _hint }] call CBA_fnc_addEventHandler;
[{ true }, { "hi" call _hint }] call CBA_fnc_waitUntilAndExecute;

// Code that runs now can, so _target is used
private _target = [0, 0, 0];
private _sorted = [[[1, 1, 0], [2, 2, 0]], [], { _x distance _target }] call BIS_fnc_sortBy;
private _near = [_sorted, { (_x distance _target) < 10 }] call BIS_fnc_conditionalSelect;
_near
