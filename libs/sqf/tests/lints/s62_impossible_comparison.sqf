#define STANCE "STANDING"

// never returned
if (stance player == "STANDING") then {};
if ("PRONED" == stance player) then {};
if (stance player != STANCE) then {};
if (behaviour player == "panic") then {};
if (admin owner player == 3) then {};

// case-sensitive
if (stance player isEqualTo "stand") then {};
if (stance player isNotEqualTo "Prone") then {};
if (stance player in ["STAND", "crouch"]) then {};
switch (stance player) do {
    case "STAND": {};
    case "Crouch";
    case "PRONE": {};
    case "LYING": {};
    default {};
};

// fine
if (stance player == "stand") then {};
if (stance player == "") then {};
if (stance player isEqualTo "STAND") then {};
if (stance player in ["STAND", "CROUCH", ""]) then {};
if (toLower stance player isEqualTo "stand") then {};
if (admin owner player == 2) then {};
if (name player == "stand") then {};
private _stance = "standing";
if (stance player == _stance) then {};
