#define WRAP(x) #x
class RscButton {
    onLoad = "hint ""first""; systemChat ""second""; alpha = 1;";
    onUnload = "hint 'ünïcödé 日本'; bravo = 2;";
    onKeyDown = "charlie = 3;" \n "delta = ""four"";" \n "echo = 5;";
    onKeyUp = WRAP(foxtrot = 6);
    onSetFocus = "golf";
};
