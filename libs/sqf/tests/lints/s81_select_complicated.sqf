// flagged: both boolean and numeric select forms evaluate the array elements
private _label = [name _unit, rank _unit] select (_unit isKindOf "Man");
private _pos = [getPos _a, getPos _b] select (_x > 5);
private _count = [1, count _list] select true;
private _negated = [name _unit, rank _unit] select (!_flag);
private _equal = [name _unit, rank _unit] select (_unit isEqualTo objNull);
private _first = [name _unit, rank _unit] select 0;
private _last = [name _unit, rank _unit] select (count _list - 1);

// fine, simple enough for threshold of 2
private _negative = [-1, count _list] select (_x > 5);

// fine, elements are simple values
private _simple = [_a, _b] select (_x > 5);
private _literals = ["a", -1] select (_x == 2);

// fine, code blocks are only stored and not run
private _code = [{ hint "a" }, { hint "b" }] select (_x > 5);

// flagged, all elements are still evaluated even with more than two elements
private _three = [name _a, name _b, name _c] select (_x > 5);
