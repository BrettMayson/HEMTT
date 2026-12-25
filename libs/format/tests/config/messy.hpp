class CfgPatches{
	class ADDON {
  name=COMPONENT_NAME;
      units[]={"a","b" , "c"};
   requiredAddons[] += { "cba_main",
"ace_main"};
        text = an unquoted  string;
   };
 };
class Empty { };
class Child:Parent  {
  MACRO(a, b)
  ANOTHER
      value = 1;   // aligned
  longer = 10;     // aligned
  x = "0.5  *  a";
};
/*
  comment
    with lines
*/
class OneLine:Base{color [ ] = {0,0 , 1};a=1;class Inner :Base { b [ ]+={1}; }; text=some  text;};
list[]=
{
  an  unquoted [ string ], other = text,
  {1,2}
};
after [ ] = {};
