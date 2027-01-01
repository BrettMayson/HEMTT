ignore1 = "abe_justText";
select1 = "call cba_fnc_someFunc"; // selected
select2 = "abe_fnc_looksLikeProjectFuncQuoted"; // selected
onTreeSelChanged = "hint 'a'"; // selected if it is an event
onUnload = "call cba_fnc_someFunc"; // selected, always code


class CfgVehicles {
    class Car {
        class ace_actions {
            condition = "someVar"; // selected
        };
        class MFD {
            action = "dontTryToEvalThisAsSQF * speed";
        };
        class EventHandlers {
            init = "unitInit = 1"; // selected
            class abe_main {
                fired = "modFired = 1"; // selected
            };
        };
        class UserActions {
            class openDoor {
                displayName = "Open Door";
                position = "door_pos";
                condition = "alive this"; // selected
                statement = "this animateDoor ['door', 1]"; // selected
            };
        };
    };
};
class zen_context_menu_actions {
    class x {
        statement = "[_groups,true] call someThing"; // selected
    };
};
class Extended_DisplayLoad_EventHandlers {
    class RscDisplayMission {
        abe_main = "anyName = 1"; // selected
        exclude = "RscDisplayOther";
    };
};
class ace_arsenal_stats {
    class abe_stat {
        stats[] = {"mass"};
        condition = "statCondition"; // selected
        textStatement = "statText"; // selected
    };
};
class Cfg3DEN {
    expression = "_this setVariable [""var"", _value];"; // selected
};
