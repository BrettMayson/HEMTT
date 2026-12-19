private _newMode = switch (combatMode player) do {
    case "RED": { "YELLOW" };
    case "YELLOW": { "WHITE" };
    case "WHITE": {"GREEN" };
    default { "BLUE"};
};

// only the pair that has a space
{{_x} forEach _this } forEach _units;
{ {_x } forEach _this} forEach _units;
{{ _x} forEach _this} forEach _units;

// the same on both sides
{_x} forEach _units;
{ _x } forEach _units;
call { };

// not in one line
{ hint "a";
    hint "b"} forEach _units;
