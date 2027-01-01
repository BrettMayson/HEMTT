waitUntil { !alive player };
waitUntil {
    player setDamage 0;
    !alive player
};

// fine
waitUntil { sleep 1; !alive player };
waitUntil {
    uiSleep 0.1;
    !alive player
};
