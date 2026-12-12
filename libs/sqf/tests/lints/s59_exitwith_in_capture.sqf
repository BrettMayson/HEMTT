private _values = [4, -1, 9];

_values apply { if (_x % 2 < 0) exitWith { 0 }; sqrt _x };
_values select { if (_x > 5) exitWith { true }; false };
_values findIf { if (_x > 5) exitWith { true }; false };
{ if (_x > 5) exitWith { true }; false } count _values;

// Good
_values apply { if (_x % 2 < 0) then { 0 } else { sqrt _x } };
{ _x > 5 } count _values;
{
    if (_x > 5) exitWith { hint str _forEachIndex };
} forEach _values;

// Wrapping in a call is allowed
_values apply { call {if (_x % 2 < 0) exitWith { 0 }; sqrt _x} };
