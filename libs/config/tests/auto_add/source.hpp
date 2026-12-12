class CfgPatches {
    class abe_main {
        units[] = {"abe_listed", "ABE_Other"};
        weapons[] = {};
        requiredVersion = 2.18;
        requiredAddons[] = {};
    };
};
class CfgVehicles {
    class Car;
    class abe_listed: Car {};
    class abe_other: Car {};
    class abe_new: Car {};
    class B_Soldier_F;
    class abex_other_mod: Car {};
};
class CfgWeapons {
    class abe_rifle {};
    class arifle_MX_F;
};
