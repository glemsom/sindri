#include <config.h>
#include <builtins.h>
#include <variables.h>
#include <shell.h>
#include <version.h>
#include <string.h>
#include <jobs.h>
#include <quit.h>
#include <builtins/common.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static void receive(void *buffer, size_t size)
{
    char *next = buffer;
    while (size) {
        ssize_t count = read(4, next, size);
        if (count < 0 && errno == EINTR)
            continue;
        if (count <= 0)
            _exit(125);
        next += count;
        size -= count;
    }
}

static int drive(WORD_LIST *args)
{
    (void)args;
    if (strcmp(dist_version, DISTVERSION) != 0 || build_version != BUILDVERSION) {
        builtin_error("Bash development headers do not match runtime version/build");
        return 125;
    }
    set_job_control(1);
    if (write(3, "ready\n", 6) != 6)
        _exit(125);
    for (;;) {
        uint32_t size;
        receive(&size, sizeof(size));
        char *command = malloc((size_t)size + 1);
        if (!command)
            _exit(125);
        receive(command, size);
        command[size] = '\0';
        int result = parse_and_execute(command, "sindri",
            SEVAL_NONINT | SEVAL_NOHIST | SEVAL_NOOPTIMIZE);
        /* The embedded evaluator has no reader loop to clear a handled SIGINT. */
        interrupt_state = 0;
        if (dprintf(3, "%s%d\n", last_asynchronous_pid > 0 ? "a" : "", result) < 0)
            _exit(125);
    }
}

static char *documentation[] = { NULL };
struct builtin sindri_driver_struct = {
    "sindri_driver", drive, BUILTIN_ENABLED, documentation, "sindri_driver", NULL
};
