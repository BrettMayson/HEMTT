private _first = {
    throw "not implemented";
    hint "unreachable";
    hint "only the first is reported";
};
{
    if (_x) then {
        continue;
        hint "unreachable";
    };
    hint "fine";
    break;
} forEach [true, false];
private _second = {
    scopeName "main";
    1 breakOut "main";
    private _unreachable = 1;
};
private _third = {
    if (true) exitWith { 1 };
    2
};

// fine
private _fourth = {
    if (_this) exitWith { 1 };
    if (_this) throw "error";
    if (_this) then { throw "error" };
    throw "last";
};
