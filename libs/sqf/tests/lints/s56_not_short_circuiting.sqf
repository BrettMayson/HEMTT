// Ignored:
a && b;
a && {call qq}; // dummy call to avoid s26
a && {(call qq) && {(call ww) && {(call ee) && {(call ff)}}}}; // correct
a && (call qq) && (call ww) && (call ee) && (call ff); // not atempting short-cirucitng (see only_code config option)

// "Wrong", but will be optimized, so also ignored
a && {(call qq)} && {(call ww)} && {(call ee)} && {(call ff)};
!(!a || {!b} || {!c} || {!d} || {!e});

// Wrong, and cannot be auto optimized
xxx && {params ["_a"]; call a} && {params ["_b"]; call b} && {params ["_c"]; call c};
xxx && { private _z = time; _z > 2 } && { private _y = player; _y == guy } && { 2 > diag_tickTime }
