#define TARGET _unit
params ["_unit", "_other", "_list"];
if (_unit == _unit) then {};
if (_unit != _UNIT) then {};
if (getPos _unit isEqualTo getPos _unit) then {};
if ((_list select 0) > (_list select 0)) then {};
if (alive _unit && {_other} && alive _unit) then {};
if (alive _unit && alive _unit) then {};
if (_list#0 isNotEqualTo _list#0) then {};

// fine
if (_unit == _other) then {};
if (random _list == random _list) then {};
if (_list deleteAt 0 == _list deleteAt 0) then {};
if (call _unit == call _unit) then {};
if (_unit == TARGET) then {};
if (1 == 1) then {};
if (_list select 0 > _list select 1) then {};
