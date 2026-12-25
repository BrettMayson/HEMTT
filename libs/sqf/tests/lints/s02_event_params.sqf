// error: not passed
_unit addEventHandler ["Engine", {
    params ["_vehicle", "_engineState", "_driver", "_other"];
}];
addMissionEventHandler ["EntityKilled", {
    _this params ["_unit", "_killer", "_instigator", "_useEffects", "_extra"];
}];
_ctrl ctrlAddEventHandler ["LBSelChanged", {
    params ["_control", "_selectedIndex", "_selection", "_extra"];
}];

// error: requires a newer version than CfgPatches
_unit addEventHandler ["HandleDamage", {
    params ["", "", "_damage", "", "", "", "", "", "_directHit", "_context"];
}];

// ok
_unit addEventHandler ["Engine", {
    params ["_vehicle", "_engineState"];
}];
_unit addEventHandler ["Engine", {
    params ["_vehicle", "_engineState", ["_driver", objNull]]; // a default, to create the variable
}];
_unit addEventHandler ["HandleDamage", {
    params ["", "", "_damage", "", "", "", "", "", ["_directHit", true], ["_context", 0]]; // supports older versions
}];
_unit addEventHandler ["Engine", {
    [1, 2, 3] params ["_a", "_b", "_c"];
    [1, 2, 3] call {
        params ["_a", "_b", "_c"];
    };
}];
_unit addEventHandler ["HitPart", {
    (_this select 0) params ["_target", "_shooter"]; // an array of hits
}];
addMissionEventHandler ["EachFrame", {
    params ["_unknown"]; // without parameters on the wiki
}];
