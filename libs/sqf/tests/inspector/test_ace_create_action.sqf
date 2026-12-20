// Indices 7 (inline position code) and 10 (variable-bound modifierFunction) receive _target, _player, _actionParams
private _modCode = { [_target, _player, _actionParams] };
private _valid = [
    "act", "Act", "", {}, { true }, { [] }, [],
    { _target modelToWorld [0, 0, 0]; [_player, _actionParams] },
    2, [], _modCode
] call ace_interact_menu_fnc_createAction;

// Type mismatch at index 7 (_target: Object) and outer-local leak at index 10
private _outer = 1;
private _invalid = [
    "act", "Act", "", {}, { true }, { [] }, [],
    { _target + 1 }, // invalid args
    2, [],
    { _outer } // undefined _outer
] call ace_interact_menu_fnc_createAction;

[_valid, _invalid, _outer]
