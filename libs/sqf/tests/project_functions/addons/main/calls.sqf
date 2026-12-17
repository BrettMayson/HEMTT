// correct
[player] call test_main_fnc_bananize;
player call test_main_fnc_bananize;
[player, 5] call test_main_fnc_bananize;
["a"] call test_main_fnc_init;
[1] call test_other_fnc_init;
[1] call test_main_fnc_unknown;

// incorrect
[player, "fast"] call test_main_fnc_bananize;
[player, {hint "a"}] spawn TEST_main_fnc_Bananize;
[] call test_main_fnc_bananize;
[1] call test_main_fnc_init;
["a"] call test_other_fnc_init;
