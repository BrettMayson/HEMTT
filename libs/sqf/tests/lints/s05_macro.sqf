#define CONDITION (alive player)
#define TRUE_VAL 1
#define FALSE_VAL 0

private _result = if CONDITION then { TRUE_VAL } else { FALSE_VAL };

#define IS_MORE _result > 0
#define ALIVE(x) (alive x)
private _more = if (IS_MORE) then { 1 } else { 0 };
// 🌭🌭🌭🌭 are more bytes than characters
private _alive = if ALIVE(player) then { 2 } else { 0 };
