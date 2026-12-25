/*
 * Arguments:
 * 0: Unit <OBJECT>
 * 1: Speed <NUMBER> (default: 10)
 *
 * Return Value:
 * None
 */
params ["_unit", ["_speed", 10]];
_unit setVelocity [0, 0, _speed];
