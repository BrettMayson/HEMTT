// if/else and then [A, B] narrowing
if (!isNil "_v1") then { hint str _v1; } else { hint str _v1; }; // undefined in else
if (isNil "_v2") then [{ hint str _v2; }, { hint str _v2; }]; // undefined in then

// `not isNil`, short-circuit && / ||, compound conditions, and code-block `isNil { _v }`
if (not isNil "_v3") then { hint str _v3; };
private _b1 = !isNil "_v4" && { _v4 == 1 };
private _b2 = isNil "_v5" || { _v5 == 1 };
if (!isNil "_a" && !isNil "_b") then { _a + _b };
if (isNil "_c" || isNil "_d") then {} else { _c + _d };
if (!isNil { _v6 }) then { hint str _v6; };

// exitWith narrowing (isolated in `call` blocks so post-exitWith guards don't bleed across cases)
call {
    if (!isNil "_v7") exitWith { hint str _v7; };
    hint str _v7; // undefined after exitWith
};
call {
    if (isNil "_v8") exitWith { hint str _v8; }; // undefined inside exitWith
    hint str _v8;
};

// Already-defined local is not clobbered (type preserved, not reported unused)
private _s = "hi";
if (!isNil "_s") then {
    private _n = _s + 1; // invalid args (String + Number)
    hint str _n;
};

[_b1, _b2]
