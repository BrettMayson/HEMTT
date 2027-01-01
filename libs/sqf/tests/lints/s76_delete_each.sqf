{ deleteVehicle _x } forEach _objects;
_objects apply { deleteVehicle _x };
(units _group + [_vehicle]) apply { deleteVehicle _x };
{ _vehicle deleteVehicleCrew _x } forEach crew _vehicle;
crew _vehicle apply { _vehicle deleteVehicleCrew _x };

// fine
_objects apply { deleteVehicle _x; _count = _count + 1 };
_objects apply { deleteVehicle (_x select 0) };
crew _other apply { _vehicle deleteVehicleCrew _x };
_dead apply { _vehicle deleteVehicleCrew _x };
deleteVehicle _objects;
