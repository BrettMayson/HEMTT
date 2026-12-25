// 38 for each of the loops
{
    if (alive _x) then {
        {
            if (_x isEqualType []) then {
                while {_x isNotEqualTo []} do {
                    if (isNull (_x deleteAt 0)) then {
                        hint "null";
                    } else {
                        if (player in _x && isServer || hasInterface) exitWith {};
                        waitUntil {sleep 1; scriptDone (_x select 0)};
                    };
                };
            };
        } forEach (_x getVariable ["abe_groups", []]);
    };
} forEach allUnits;
{
    if (alive _x) then {
        {
            if (_x isEqualType []) then {
                while {_x isNotEqualTo []} do {
                    if (isNull (_x deleteAt 0)) then {
                        hint "null";
                    } else {
                        if (player in _x && isServer || hasInterface) exitWith {};
                        waitUntil {sleep 1; scriptDone (_x select 0)};
                    };
                };
            };
        } forEach (_x getVariable ["abe_groups", []]);
    };
} forEach vehicles;

// each is simple on its own
["abe_started", {
    if (isServer) then { hint "server" };
}] call CBA_fnc_addEventHandler;
["abe_stopped", {
    if (isServer) then { hint "stopped" };
}] call CBA_fnc_addEventHandler;
