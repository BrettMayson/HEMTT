// nested
r = a && {b} && {c};
r = a || {b} || {c};
r = a && {b} && {c} && {d} && {e};
r = a and {b} and {c};
r = a && {b && {c}} && {d};
r = a && {b} && {private _t = c; systemChat str _t; _t};
r = a && {b} && {if (c) exitWith {false}; d};
r = a && {[c] call {params ["_x"]; _x}} && {d}; // params is in its own scope
if (a && {b} && {c}) then { r = d || {e} || {f} };

// only within a run of the same command
r = a && {b} && {c} || {d} || {e};
r = (a || {b}) && {c} && {d};

// already short, or not a short circuit
r = a && {b};
r = a && {b && {c}};
r = a && b && {c};
r = a && {b} && c;
r = a && {b} || {c};
r = a && {b} && _code;

// the 2nd condition has to keep its own scope
r = a && {private _t = b; systemChat str _t; _t} && {_t};
r = a && {_t = b; _t} && {_t};
r = a && {params ["_t"]} && {_t};
r = a && {_this params ["_t"]} && {_t};
r = a && {private "_t"} && {_t};
r = a && {if (b) exitWith {true}} && {c};
r = a && {b || (call c breakOut "main")} && {d};
r = a && {} && {b};

// only the part after it can be nested
r = a && {params ["_t"]} && {b} && {c};
r = a && {b} && {params ["_t"]} && {c};
