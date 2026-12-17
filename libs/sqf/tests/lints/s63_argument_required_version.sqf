// the addon requires 2.00
player setDamage [1, true, player]; // 2.12
createMarker ["marker", getPosATL player, 1, player]; // 2.02
player disableAI "HEARING"; // 2.22
vehicle player currentVisionMode []; // 2.08
player setDamage [1, true, player, player]; // only the arguments that are newer

// fine
player setDamage [1, true];
player disableAI "MOVE";
player disableAI "PATH"; // 1.62
currentVisionMode player;
