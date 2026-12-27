_a set [count _a, _value];

_a set [count _a, _value];

private _b = [];
_b set [count _b, 42];

// brackets are needed
_a set [count _a, _b select 0];
