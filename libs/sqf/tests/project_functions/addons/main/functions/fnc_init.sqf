/*
 * Arguments:
 * 0: Name <STRING>
 *
 * Return Value:
 * None
 *
 * Example:
 * ["a"] call test_other_fnc_init // copied from the wrong function
 */
params ["_name"];
systemChat _name;
