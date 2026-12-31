#define STRING2(x) #x
#define STRING(x) STRING2(x)
#define SYMBOL(name) STRING(__USER_LABEL_PREFIX__) name
