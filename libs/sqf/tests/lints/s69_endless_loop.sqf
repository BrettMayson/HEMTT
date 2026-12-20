while {true} do {
    player setDamage 0;
};
while {true} do {
    call { player setDamage 0; };
};

// fine
while {true} do {
    player setDamage 0;
    sleep 1;
};
while {true} do {
    if (!alive player) exitWith {};
};
while {true} do {
    { if (_x) then { break }; } forEach [true, false];
};
while {true} do {
    call my_fnc_wait;
};
while {alive player} do {
    player setFuel 1;
};
