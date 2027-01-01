"this does nothing";
5;
true;
_unit;
[_unit, _vehicle];
{ hint "never called" };
hint "this is fine";

private _fnc_test = {
    "also nothing";
    "this is the return value"
};

if (true) then {
    "nothing here either";
    hint "ok";
};

// fine, the only statement in the block is its return value
private _fnc_single = {
    "a string"
};

if (true) then {
    true
};
