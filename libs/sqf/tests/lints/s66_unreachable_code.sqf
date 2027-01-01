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
private _fourth = {
    scopeName "outer";
    if (_this) then {
        breakTo "outer";
        hint "unreachable";
    };
    hint "fine";
};
for "_i" from 0 to 5 do {
    switch (_i) do {
        case 1: {
            break;
            hint "unreachable";
        };
        default {
            call {
                continueWith 1;
                hint "unreachable";
            };
        };
    };
};
waitUntil {
    breakWith true;
    hint "unreachable";
};

// fine
private _fifth = {
    if (_this) exitWith { 1 };
    if (_this) throw "error";
    if (_this) then { throw "error" };
    throw "last";
};
// the game ignores these, the code after them runs
private _sixth = {
    scopeName "main";
    breakTo "main";
    hint "runs";
    break;
    hint "runs";
    if (_this) then {
        continue;
        hint "runs";
    };
};
[1] apply {
    0 spawn {
        break;
        hint "runs";
    };
    with uiNamespace do {
        hint "fine";
    };
};
