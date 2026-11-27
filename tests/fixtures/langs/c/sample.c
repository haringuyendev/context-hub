#include <stdio.h>

struct Greeter { int x; };

int helper(void) {
    return 1;
}

int run(void) {
    return helper();
}
