// A function file used as an event handler callback, the engine sets these
removeMissionEventHandler [_thisEvent, _thisEventHandler];
systemChat str _thisArgs;
[player, "event", _thisScriptedEventHandler] call BIS_fnc_removeScriptedEventHandler;
