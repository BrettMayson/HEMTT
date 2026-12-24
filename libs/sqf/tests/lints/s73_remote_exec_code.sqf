[[], { player setDamage 0 }] remoteExec ["call", -2];
[[], { player setDamage 0 }] remoteExecCall ["BIS_fnc_spawn"];
"script.sqf" remoteExec ["execVM"];
[] remoteExec "spawn";

// fine
[] remoteExec ["abe_fnc_heal", -2];
"hello" remoteExec ["hint"];
private _name = "call";
[] remoteExec [_name, 2];
