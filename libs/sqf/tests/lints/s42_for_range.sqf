for [{ _i = 0 }, { _i < 10 }, { _i = _i + 1 }] do { /* forCode */ };

for [{ _i = 10 }, { _i > 0 }, { _i = _i - 1 }] do { /* forCode */ };

// inclusive already
for [{ _i = 0 }, { _i <= 10 }, { _i = _i + 1 }] do { /* forCode */ };
for [{ _i = 10 }, { _i >= 0 }, { _i = _i - 2 }] do { /* forCode */ };

// the last value is 9, not 10 or 11
for [{ _i = 0 }, { _i < 11 }, { _i = _i + 3 }] do { /* forCode */ };
for [{ _i = 0 }, { _i <= 1 }, { _i = _i + 0.25 }] do { /* forCode */ };

// not reported: can't be sure of the last value, never runs, never ends, or other variables
for [{ _i = 0 }, { _i < 1 }, { _i = _i + 0.1 }] do { /* forCode */ };
for [{ _i = 10 }, { _i < 10 }, { _i = _i + 1 }] do { /* forCode */ };
for [{ _i = 0 }, { _i < 10 }, { _i = _i - 1 }] do { /* forCode */ };
for [{ _i = 0 }, { _j < 10 }, { _i = _i + 1 }] do { /* forCode */ };
for [{ _i = 0 }, { _i < 10 }, { _i = _j + 1 }] do { /* forCode */ };
