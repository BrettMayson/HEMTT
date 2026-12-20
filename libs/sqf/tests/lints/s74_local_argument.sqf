cursorObject setFuel 1;
{ _x allowDamage false } forEach allPlayers;
{
    removeAllWeapons _x;
    { _x setFuel 1 } forEach _this;
} forEach ((allPlayers select { alive _x }) - [player]);
private _target = cursorTarget;
_target setFuel 1;

// only with `check_all`
(vehicle player) setVelocity [0, 0, 0];
{ _x allowDamage false } forEach allUnits;
{ _x setFuel 1 } forEach (vehicles select { alive _x });

// fine
player setFuel 1;
cursorObject setDamage 1;
[cursorObject, 1] remoteExec ["setFuel", cursorObject];
{ _x setFuel 1 } forEach _this;
private _other = cursorObject;
_other = player;
_other setFuel 1;
params ["_unit"];
_unit setFuel 1;
