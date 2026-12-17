player setPos [0,1,0];
alive player;
(vehicle player) setFuel true; // bad args: takes number 0-1

params ["_var1", objNull];
params [["_var2", "", ""]];
params [["_var3", objNull, [false, 0]]];

player setVariable 0;

// == and != can't compare arrays, code or hashmaps
if ((getPos player) != "") then {};
if ([1, 2] == [1, 2]) then {};
if ({true} == {true}) then {};
if (createHashMap != createHashMap) then {};
[[getPos player, "Player"], [getPos cameraOn, "Camera"]] findIf { _x == "" };
// or values of different types
if (1 == "1") then {};
if (player != "player") then {};

// fine
if (primaryWeapon player != "") then {};
if ((primaryWeaponItems player) isNotEqualTo []) then {};
params ["_unknown"];
if (_unknown == "") then {};
if (side player != west) then {};

// contents of arrays
player setPos [0, "1", 0];
player setPos [0];
player setVectorDirAndUp [[0, 1, 0], [0, 0, "1"]];
"marker" setMarkerPosLocal ["1", 2];

// fine
player setPos [];
player setVectorDirAndUp [[0, 1, 0], [0, 0, 1]];
params ["_x1", "_y1"];
"marker" setMarkerPosLocal [_x1, _y1];
