// Inline, variable-bound, and #base multi-parent declarations
private _getMethod = { _self get "v" };
private _p1 = [["fn1", { _self get "a" }]];
private _p2 = [["fn2", _getMethod]];
private _decl = [
    ["#base", [_p1, _p2]],
    ["#create", { _self set ["v", 7]; }],
    ["getInfo", _getMethod]
];
private _obj = createHashMapObject [_decl];
private _inline = createHashMapObject [[
    ["#create", { _self set ["x", 1]; }],
    ["getX", { _self get "x" }]
]];

// _self is HashMap in both #create and regular methods
private _badSelf = createHashMapObject [[
    ["#create", { _self + 1 }], // invalid args
    ["bad", { _self + 1 }] // invalid args
]];

// #create reads outer local and constructor args; regular method runs in an isolated scope
private _outer = 42;
private _scoping = createHashMapObject [
    [
        ["#create", {
            _self set ["outer", _outer];
            _self set ["arg", _this];
        }],
        ["m", { _self set ["outer", _outer]; }] // undefined _outer
    ],
    ["hello"]
];

[_obj, _inline, _badSelf, _scoping]
