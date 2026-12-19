{ deleteVehicle _x } forEach _objects;
{ deleteVehicle _x } forEach (units _group + [_vehicle]);
{ _vehicle deleteVehicleCrew _x } forEach crew _vehicle;

// fine
{ deleteVehicle _x; _count = _count + 1 } forEach _objects;
{ deleteVehicle (_x select 0) } forEach _objects;
{ _vehicle deleteVehicleCrew _x } forEach crew _other;
{ _vehicle deleteVehicleCrew _x } forEach _dead;
deleteVehicle _objects;
