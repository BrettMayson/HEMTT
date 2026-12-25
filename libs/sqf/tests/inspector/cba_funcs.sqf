// first arg needs to be STRING
[] call cba_fnc_localEvent; // missing
[6,7] call cba_fnc_localEvent; // wrong type
6 call cba_fnc_localEvent; // wrong type
["eventName", true] call cba_fnc_localEvent; // OK
"event" call cba_fnc_localEvent; // OK
["event", [], false] call cba_fnc_localEvent; // OK (extra args)

[player] call BIS_fnc_getUnitByUID; // wrong type
["uid"] call BIS_fnc_getUnitByUID; // OK (single argument in an array)
"uid" call BIS_fnc_getUnitByUID; // OK
[player, missionNamespace getVariable "machine"] call CBA_statemachine_fnc_getCurrentState; // OK (objects have variables)
(player call CBA_fnc_headDir) select 0; // OK (return types are not checked)
