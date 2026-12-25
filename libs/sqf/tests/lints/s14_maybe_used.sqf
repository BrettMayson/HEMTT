#define TRACE_1(MSG,ARG1)
private _traced = 1; // "ü" only used by a macro that is empty in normal builds
TRACE_1("traced",_traced);

private _maybe = 2; // might be used by the function, only reported with --pedantic
[] call abe_fnc_something;

private _last = 3; // nothing is called after this
