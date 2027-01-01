

params["_unit",["_amount",1,[0]]]  ;
if(_amount>1&&{alive _unit})then{
  {_x setDamage [ 1,false ]}forEach units _unit ;
	private _a=_amount*-1;
   _a = _a max -89 min MAX;
        _unit setDir -90;
    _unit setVectorUp[0,0,- 1];
    if !(isNil"_a") exitWith {} ;
    LOG ("not a command");
    LOG("a macro");
    hint(str _a);
}else{
hint "no" };



[{
hint "a";
},[],
1] call CBA_fnc_waitAndExecute;
