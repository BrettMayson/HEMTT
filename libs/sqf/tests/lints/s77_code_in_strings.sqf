params ["_unit"];
// used in the string
private _class = "rifle";
"configName _x == _class" configClasses (configFile >> "CfgWeapons");
configProperties [configFile >> "CfgWeapons", toString {configName _x != _class}];
configProperties [configFile >> "CfgWeapons", 'configName _x == _clas'];

// runs later, so the variable is gone
private _name = "someone";
_unit addAction ["Talk", {hint "hello"}, nil, 1, false, true, "", "_this distance _target < 3 && {name _target == _name}"];
_unit addEventHandler ["Killed", "params ['_unit', '_killer']; systemChat ""killed by "" + _killer"];

// the positions after quotes in the string have to be right
waypoint1 setWaypointStatements ["true", "hint ""ü""; private _unused = 1; systemChat _missing"];

// the code of compile is called with the variables around it
private _text = call compile "name _unit + _missing";
hint _text;
call compile _text;
"hint str this" call compile "hint _this";

// runs before createUnit returns, so it can use the variables around it
type1 createUnit [[0, 0, 0], group1, "this setVariable ['a', _class]; this setVariable ['b', _missing]"];

// something that has a suggestion
onMapSingleClick "if (_shift) then {_pos} else {_alt}; private _a = if (_shift) then {1} else {""a""}";
