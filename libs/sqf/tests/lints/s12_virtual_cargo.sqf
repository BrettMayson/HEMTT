params ["_box"];
// fine, the virtual cargo of every arsenal
missionNamespace call BIS_fnc_getVirtualItemCargo;
[missionNamespace, "ItemMap", true] call BIS_fnc_addVirtualItemCargo;
[missionNamespace, ["B_Kitbag_mcamo"]] call BIS_fnc_removeVirtualBackpackCargo;
// fine, of an object
_box call BIS_fnc_getVirtualItemCargo;
player call BIS_fnc_getVirtualItemCargo;
// anything else is still wrong
"box" call BIS_fnc_getVirtualItemCargo;
["box", "ItemMap"] call BIS_fnc_addVirtualItemCargo;
