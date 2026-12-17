#define MODE "AWRE"

// a typo, with a suggestion
player setBehaviour "COMABT";
player setBehaviour 'COMABT';
player setUnitPos "STANDING";
player disableAI "MOVEMENT";
[] call { player setBehaviour MODE };

// nothing close to it
player setBehaviour "party";

// inside of an array
player createDiaryRecord ["Diary", ["Title", "Text"], taskNull, "SUCCEDED"];

// functions, with options.check_function_calls
["my_task", "SUCEEDED"] call BIS_fnc_taskSetState;
["my_task", "SUCCEEDED"] call BIS_fnc_taskSetState;

// options.ignore
"marker" setMarkerBrushLocal "my_brush";
"marker" setMarkerBrushLocal "MyBrush";

// fine
player setBehaviour "COMBAT";
player setBehaviour "combat";
player setUnitPos "Up";
player createDiaryRecord ["Diary", ["Title", "Text"], taskNull, ""];
params [["_behaviour", "", [""]]];
player setBehaviour _behaviour;
player setBehaviour (["SAFE", "AWARE"] select (random 1 > 0.5));
