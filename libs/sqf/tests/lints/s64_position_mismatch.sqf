#define POSITION getPosASL player

private _crate = cursorObject;
_crate setPosATL (getPosASL player);
_crate setPosASL (getPosATL player);
_crate setPosATL (POSITION);

// through a variable
private _position = getPosASL player;
_crate setPosATL _position;

// inside of an array
lineIntersectsSurfaces [getPosATL player, eyePos player, player];

// fine
_crate setPosASL (getPosASL player);
_crate setPosATL (ASLToATL getPosASL player);
_crate setPosASL (getPosWorld player);
_crate setPosATL [0, 0, 0];
params ["_unknown"];
_crate setPosATL _unknown;
private _height = getPosATL player;
_height set [2, (getPosASL player) select 2];
_crate setPosASL _height;
