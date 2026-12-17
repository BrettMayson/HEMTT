params ["_languageKey", "_languageName", "_count"];

// reported: a quoted local variable compared with a literal
if (_languageKey isEqualTo "" || {"_languageName" isEqualTo ""}) exitWith {false};
if ("_count" == 0) then {};
if (5 != "_count") then {};
if ("_languageName" isNotEqualTo "en") then {};

// not reported
if (_languageName isEqualTo "") then {};
if (_languageKey == "_languageName") then {}; // compared with a variable, could be a variable name
if ("hello" == "") then {}; // not shaped like a local variable
if ("_" == "") then {};
if (isNil "_languageName") then {};
