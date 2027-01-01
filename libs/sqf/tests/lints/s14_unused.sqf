private _z = 5; // and never used
params ["_something"];

private _x = 10;
_x = 11; // overwritten before use
systemChat str _x; // later used once

private _modeName = "Single"; // used by the code in the string
configProperties [configFile >> "CfgWeapons", "isClass _x && {configName _x == _modeName}", false];
private _otherMode = "FullAuto"; // same with toString
configProperties [configFile >> "CfgWeapons", toString {configName _x == _otherMode}, false];
