class CfgRemoteExec {
    class Functions {
        mode = 1;
        class test_fnc_openDoor { allowedTargets = 2; };
        class bis_fnc_spawn {}; // invalid
    };
    class Commands {
        mode = 1;
        class call { allowedTargets = 2; }; // invalid
        class hint {};
    };
    class call {}; // not a list
};
