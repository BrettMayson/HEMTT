params ["_vehicle", "_points"];

{
    points = points + (_x getVariable ["points", 0]);
    publicVariable "points";
    _vehicle setVariable ["points", points, true];
    { _vehicle setVariable ["nested", _points, 2] } forEach units _x;
} forEach allPlayers;

{ "Hello" remoteExec ["hint", _x] } forEach allPlayers;
for "_i" from 0 to 5 do { publicVariableServer "points"; };

addMissionEventHandler ["EachFrame", {
    player setVariable ["looking", getCameraViewDirection player, true];
    call { publicVariable "points" };
    if (points > 5) then { publicVariable "points" };
    if (points < 5) exitWith {};
    publicVariable "points";
}];
[{ ["event", _this] call CBA_fnc_globalEvent }, 0] call CBA_fnc_addPerFrameHandler;
onEachFrame { [] remoteExec ["update", 2] };

// fine
[{ ["event", _this] call CBA_fnc_globalEvent }, 0.5] call CBA_fnc_addPerFrameHandler;
{
    _x setVariable ["points", 0, true];
    _vehicle setVariable ["local", 0];
    _vehicle setVariable ["local", 0, false];
    (name _x) remoteExec ["hint", _x];
    _vehicle setVariable [name _x, 0, true];
    private _group = group _x;
    _group setVariable ["points", 0, true];
    ["hello"] remoteExec ["systemChat", owner _x];
} forEach allPlayers;
{ publicVariable "points"; sleep 1; } forEach allPlayers;
while {true} do { publicVariable "points"; };
