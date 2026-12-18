#define COMPONENT valid
#define PREFIX fix
#define DOUBLE(a,b) a##_##b
#define FUNC(var) DOUBLE(PREFIX,DOUBLE(COMPONENT,DOUBLE(fnc,var)))
