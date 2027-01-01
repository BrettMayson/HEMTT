// What is left out by an #ifdef can be what a lint did not find
params ["_vehicles", "_array", "_item"];
private _used = 1;
private _unused = 2;
#ifdef DEBUG_MODE_FULL
    diag_log _used; // not _unused
#endif

while {true} do { // fine, waits in debug mode
    player setDamage 0;
    #ifdef DEBUG_MODE_FULL
        sleep 1;
    #endif
};
while {true} do { // never waits
    player setDamage 0;
    #ifdef DEBUG_MODE_FULL
        // sleep 1;
        hint "loop";
    #endif
};

{ // fine, does more in debug mode
    #ifdef DEBUG_MODE_FULL
        diag_log _x;
    #endif
    deleteVehicle _x;
} forEach _vehicles;
{ deleteVehicle _x } forEach _vehicles;
{ // fine, uses _forEachIndex in debug mode
    hint str _x;
    #ifdef DEBUG_MODE_FULL
        diag_log _forEachIndex;
    #endif
} forEach _vehicles;

if !(_item in _array) then { // fine, does more in debug mode
    #ifdef DEBUG_MODE_FULL
        diag_log _item;
    #endif
    _array pushBack _item;
};
if !(_item in _array) then { _array pushBack _item };

private _mode = "normal"; // not reported, only overwritten without FEATURE
#ifndef FEATURE
_mode = "simple";
#endif
systemChat _mode;

private _always = "normal"; // reported, overwritten with any macros
_always = "simple";
systemChat _always;

private "_declared"; // not reported, assigned in one of two places
#ifdef FEATURE
_declared = 1;
#else
_declared = 2;
#endif
systemChat str _declared;

waitUntil {
    #ifdef FEATURE
    sleep 1;
    #endif
    isNull player
};
