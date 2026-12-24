private _class = "rifle";
configProperties [configFile >> "CfgWeapons", "isClass _x && {configName _x == _class"];
waypoint setWaypointStatements ["true", "hint ""done"";; deleteVehicle (this"];
player addAction ["Open", "scripts\open.sqf"];
player addAction ["Open", {hint "open"}, nil, 1, false, true, "", "alive _target &&"];
