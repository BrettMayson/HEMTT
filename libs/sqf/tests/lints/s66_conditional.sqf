// the exit is not there with other macros
#ifndef PERFORMANCE_COUNTERS
if (true) exitWith { hint "not enabled" };
#endif
hint "fine, this runs with PERFORMANCE_COUNTERS";

private _same_branch = {
    #ifndef PERFORMANCE_COUNTERS
    throw "not enabled";
    hint "unreachable, both are in the same branch";
    #endif
    hint "fine";
};
private _in_else = {
    #ifdef PERFORMANCE_COUNTERS
    hint "left out";
    #else
    if (true) exitWith {};
    #endif
    hint "fine";
};
private _after_conditional = {
    #ifndef PERFORMANCE_COUNTERS
    if (true) exitWith {};
    #endif
    throw "always";
    #ifndef OTHER
    hint "unreachable, throw is always there";
    #endif
};
private _nested = {
    #ifndef PERFORMANCE_COUNTERS
    throw "outer";
    #ifndef OTHER
    hint "unreachable, only there with the throw";
    #endif
    #endif
};
#define ENABLED true
#define ALWAYS_EXIT if (true) exitWith {}
private _macro = {
    if (ENABLED) exitWith {};
    hint "fine, the macro can be something else";
};
private _whole_macro = {
    ALWAYS_EXIT;
    hint "unreachable";
};
