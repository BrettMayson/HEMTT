class CfgVehicles {
    class Car;
    class Truck; // never used
    #ifdef WITH_CARS
    class My_Car: Car {}; // Truck
    #endif
};
