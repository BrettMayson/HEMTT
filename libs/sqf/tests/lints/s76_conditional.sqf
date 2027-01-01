{ // fine, does more with DEBUG_MODE_FULL
    #ifdef DEBUG_MODE_FULL
        diag_log _x;
    #endif
    deleteVehicle _x;
} forEach _objects;
_objects apply { // fine, also when it is after the last statement
    deleteVehicle _x;
    #ifdef DEBUG_MODE_FULL
        diag_log _x;
    #endif
};
#ifndef DEBUG_MODE_FULL
{ deleteVehicle _x } forEach _objects; // the whole loop is in the branch
#endif
