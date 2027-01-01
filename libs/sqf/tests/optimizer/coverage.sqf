#define TWICE(x) hint x; hint x
private _a = 1; _a = 2;
TWICE("a");
if (_a == 2) then {
    hint "b";
} else { hint "c" };
switch (_a) do {
    private _b = 3;
    case 1;
    case 2: { hint "d" };
    default {
        hint "e";
    };
};
{} forEach [];
_a = [{ _x }, {
    _a && {_b}
}];
_a
