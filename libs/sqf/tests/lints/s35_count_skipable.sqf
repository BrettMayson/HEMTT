{alive _x} count allUnits > 0;

count [] == 0; // ignore
{ x } count [] >= 2; // ignore

if ({alive _x && {_x distance player < 50}} count (units group player) isEqualTo 0) then {};
if (({side _x == west} count crew vehicle player) != 0) then {}; // no suggestion, because of the parentheses
0 < {_x in [1, 2]} count [1, 2, 3];
#define IS_UP alive _x
{IS_UP} count allUnits == 0; // no suggestion, it would expand the macro

// has to run for all of them
{_x setDamage 1; alive _x} count allUnits == 0;
{_x call abe_fnc_heal} count allUnits > 0;
{found = _x; true} count [1, 2] > 0;
{[1] pushBack _x; true} count [1, 2] > 0;
{alive _x} count allUnits >= 0; // always true
