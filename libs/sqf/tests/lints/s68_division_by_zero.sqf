#define SCALE 0
params ["_hits"];
private _first = _hits / 0;
private _second = _hits / -0.0;
private _third = _hits / SCALE;

// fine
private _fourth = _hits / 1;
private _fifth = 0 / _hits;
private _sixth = _hits * 0;
