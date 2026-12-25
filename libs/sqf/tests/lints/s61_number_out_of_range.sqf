#define FULL_TANK 100

vehicle player setFuel 50; // a percentage
vehicle player setFuel -0.5;
vehicle player setFuel FULL_TANK;

// assigned to a variable
private _fuel = 50;
vehicle player setFuel _fuel;

// fine
vehicle player setFuel 0;
vehicle player setFuel 0.5;
vehicle player setFuel 1;
vehicle player setFuel (0.5 + 2);
