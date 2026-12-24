PixelShaderID = "Super";
VertexShaderID = "Super";
class Stage1 {
    texture = "a3\test\box_SMDI.paa"; // invalid, specular in normal
};
class Stage2 {
    texture = "a3\test\box_ca.paa"; // valid, works as a detail
};
class Stage3 {
    texture = "a3\test\box_as.paa"; // invalid, shadow in macro
};
class Stage4 {
    texture = "#(argb,8,8,3)color(1,1,1,1,AS)"; // valid, procedural
};
class Stage5 {
    texture = "a3\test\box_nohq.paa"; // invalid, normal in specular
};
class Stage6 {
    texture = "a3\test\box_nohq.paa"; // valid, not checked
};
class StageTI {
    texture = "a3\test\box_ti_ca.paa"; // valid
};
