private _values = [4, -1, 9];

_values apply { if (_x % 2 < 0) exitWith { 0 }; sqrt _x };
_values select { if (_x > 5) exitWith { true }; false };
_values findIf { if (_x > 5) exitWith { true }; false };
{ if (_x > 5) exitWith { true }; false } count _values;
_map getOrDefaultCall ["key", { if (_value < 0) exitWith { 0 }; sqrt _value }, true];
if (_mode isEqualTo "") then {
    _mode = _map getOrDefaultCall [
        _key,
        {
            private _modes = getArray (configFile >> "CfgWeapons" >> _key >> "modes");
            if (_modes isEqualTo []) exitWith { "" };
            _modes select 0
        },
        true
    ];
};
isNil { if (_x > 5) exitWith { nil }; _x };

// Good
_values apply { if (_x % 2 < 0) then { 0 } else { sqrt _x } };
{ _x > 5 } count _values;
{
    if (_x > 5) exitWith { hint str _forEachIndex };
} forEach _values;

// Wrapping in a call is allowed
_values apply { call {if (_x % 2 < 0) exitWith { 0 }; sqrt _x} };
_map getOrDefaultCall ["key", { call { if (_value < 0) exitWith { 0 }; sqrt _value } }, true];

// Not the code of `getOrDefaultCall` itself
_map getOrDefaultCall ["key", { if (_value < 0) then { 0 } else { sqrt _value } }, true];
_map getOrDefaultCall ["key", { { if (_forEachIndex > 5) exitWith {} } forEach _values; 1 }];
_map getOrDefaultCall ["key", _code];
isNil { call { if (_x > 5) exitWith { nil }; _x } };
isNil "_x";
