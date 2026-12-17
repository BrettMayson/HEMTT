// error: the types come from the event
player addEventHandler ["Killed", {
    params ["_unit", "_killer"];
    _killer setDamage "1";
    _killer + 1;
}];
player addEventHandler ["Killed", {
    _this params ["", ["_killer", objNull]];
    _killer + 1;
}];
addMissionEventHandler ["EntityKilled", {
    private _killer = _this select 1;
    params ["_unit"];
    count _unit;
    [_killer] call BIS_fnc_spawnGroup;
}];
(group player) addEventHandler ["UnitJoined", {
    params ["_group", "_newUnit"];
    _group setDamage 1;
}];
addUserActionEventHandler ["ReloadMagazine", "Activate", {
    params ["_activated"];
    _activated + 1;
}];
["CAManBase", "fired", {
    params ["_unit", "_weapon"];
    _weapon setDamage 1;
}] call CBA_fnc_addClassEventHandler;
[player, "Fired", {
    params ["_unit", "_weapon"];
    _weapon setDamage 1;
}] call CBA_fnc_addBISEventHandler;

// ok
player addEventHandler ["Killed", {
    params ["_unit", "_killer"];
    _killer setDamage 1;
    [1] call {
        params ["_number"];
        _number + 1;
    };
    [1] spawn {
        params ["_number"];
        _number + 1;
    };
    [{
        params ["_number"];
        _number + 1;
    }, 1] call CBA_fnc_execNextFrame;
    [1] call {
        (_this select 0) + 1;
    };
}];
player addEventHandler ["Killed", {
    params ["_unit", ["_number", 1, [0]]]; // types in the code are used
    _number + 1;
}];
player addEventHandler ["HitPart", {
    (_this select 0) params ["_target"];
    { _x params ["_target"]; _target setDamage 1; } forEach _this;
}];
player addEventHandler ["NotAnEvent", {
    params ["_anything"];
    _anything + 1;
}];
player addEventHandler ["MyModEvent", {}]; // ignored in the config
player addEventHandler ["Killed", {
    (_this select 5) setDamage 1; // a bool
    _this set [5, player];
    (_this select 5) setDamage 1; // no longer known
}];
