// Reading outer local after privateAll -> Undefined
private _a = 1;
call { privateAll; hint str _a; }; // undefined _a

// Same-scope var declared before privateAll stays accessible (Arma 3 engine verified)
call { private _b = 10; privateAll; hint str _b; };

// Unary call _this after privateAll -> Undefined; binary call _this -> ok
call { privateAll; hint str _this; }; // undefined _this
[99] call { privateAll; hint str _this; };

// Assigning after privateAll (and in child `if`) suppresses NotPrivate and does not widen outer _a
private _fn = {
    privateAll;
    _direct = "inner_only";
    private _inner = 10;
    if (true) then {
        _inner = 20;
        _a = "str";
        hint str _a;
    };
    hint (_direct + str _inner + str _this);
};
[42] call _fn;
private _n = _a + 2;

// Child `if` inside privateAll cannot read outer local
call {
    privateAll;
    if (true) then {
        hint str _n; // undefined _n
    };
};
_n
