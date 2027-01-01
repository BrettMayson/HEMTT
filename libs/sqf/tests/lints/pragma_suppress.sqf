#pragma hemtt suppress sqf.if_not_else
if (!alive player) then { hint "suppressed" } else { hint "b" };
if (!alive player) then { hint "reported" } else { hint "b" };
#pragma hemtt suppress sqf.command_case file
#pragma hemtt suppress sqf.not_a_lint
#pragma hemtt suppress config.file_type
HINT "suppressed";
if (!alive player) then { HINT "reported once" } else { hint "b" };
#pragma hemtt suppress sqf.event_unknown
player addEventHandler ["Banana", {}];
player addEventHandler ["Banana", {}];
