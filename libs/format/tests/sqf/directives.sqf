#include "script_component.hpp"
#define LIST \
  1,   2, \
      3 \

  private _a = [LIST];
if (_a) then {
#ifdef DEBUG
    if (_b) then {
#else
    if (_c) then {
#endif
  hint "a";
  };
};
  #define AFTER 1
