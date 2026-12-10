// A C task owns its call stack until it returns. At an exported task, hand
// control to the calling SV process, which may suspend in the ordinary
// scheduler. Only one side runs at a time, including across nested imports.
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "sv_dpi.h"

typedef struct invocation {
    struct invocation *next;
    long long handle;
    size_t argument_count, value_count;
    pthread_t worker;
    pthread_mutex_t lock;
    pthread_cond_t turn;
    int running, stop, started, request, entry;
    svScope scope;
    int64_t *arguments;
    int64_t *callback;
} invocation;

// The scheduler thread owns the list. A worker only touches its own call.
static _Thread_local invocation *active;
static _Thread_local unsigned long long serial;
typedef struct { int scope; size_t count; int context; } signature;
static const signature entries[];
static const size_t entry_count;
static invocation *lookup(long long handle) {
    for (invocation *call = active; call; call = call->next)
        if (call->handle == handle) return call;
    return NULL;
}
static _Thread_local invocation *current;
static const char *const scope_names[];
static const size_t scope_count;
static int invoke(invocation *call);

svScope svGetScope(void) { return current ? current->scope : NULL; }
svScope svSetScope(const svScope scope) {
    svScope previous = svGetScope();
    if (current) current->scope = scope;
    return previous;
}
svScope svGetScopeFromName(const char *name) {
    for (size_t i = 0; name && i < scope_count; ++i)
        if (strcmp(name, scope_names[i]) == 0) return &scope_names[i];
    return NULL;
}

static void handoff(invocation *call, int request) {
    call->request = request;
    call->running = 0;
    pthread_cond_signal(&call->turn);
}

static int callback(int request, int64_t *values, size_t count) {
    invocation *call = current;
    if (!call) return 1;
    pthread_mutex_lock(&call->lock);
    call->callback = values;
    call->value_count = count;
    if (!entries[call->entry].context) request = -1;
    handoff(call, request);
    while (!call->running && !call->stop)
        pthread_cond_wait(&call->turn, &call->lock);
    int stop = call->stop;
    pthread_mutex_unlock(&call->lock);
    if (stop) pthread_exit(NULL);
    return 0;
}

static void *worker(void *arg) {
    invocation *call = current = arg;
    int status = invoke(call);
    pthread_mutex_lock(&call->lock);
    handoff(call, status == 0 ? 0 : -1);
    pthread_mutex_unlock(&call->lock);
    return NULL;
}

long long celox_dpi_begin(int entry) {
    if (entry < 0 || (size_t)entry >= entry_count) return 0;
    size_t count = entries[entry].count;
    invocation *call = calloc(1, sizeof(*call));
    if (!call) return 0;
    call->arguments = calloc((size_t)count, sizeof(*call->arguments));
    if ((count && !call->arguments) || pthread_mutex_init(&call->lock, NULL)) {
        free(call->arguments);
        free(call);
        return 0;
    }
    if (pthread_cond_init(&call->turn, NULL)) {
        pthread_mutex_destroy(&call->lock);
        free(call->arguments);
        free(call);
        return 0;
    }
    call->callback = call->arguments;
    call->entry = entry;
    call->scope = entries[entry].context ? &scope_names[entries[entry].scope] : NULL;
    call->value_count = call->argument_count = count;
    do { call->handle = (long long)++serial; } while (!call->handle || lookup(call->handle));
    call->next = active;
    active = call;
    return call->handle;
}

long long celox_dpi_get(long long handle, int index) {
    invocation *call = lookup(handle);
    return call && index >= 0 && (size_t)index < call->value_count ? call->callback[index] : 0;
}
void celox_dpi_set(long long handle, int index, long long value) {
    invocation *call = lookup(handle);
    if (call && index >= 0 && (size_t)index < call->value_count) call->callback[index] = value;
}
int celox_dpi_step(long long handle) {
    invocation *call = lookup(handle);
    if (!call || (call->started && call->request <= 0)) return -1;
    pthread_mutex_lock(&call->lock);
    call->running = 1;
    if (!call->started) {
        if (pthread_create(&call->worker, NULL, worker, call)) {
            pthread_mutex_unlock(&call->lock);
            return -1;
        }
        call->started = 1;
    } else {
        pthread_cond_signal(&call->turn);
    }
    while (call->running) pthread_cond_wait(&call->turn, &call->lock);
    int request = call->request;
    if (request <= 0) {
        call->callback = call->arguments;
        call->value_count = call->argument_count;
    }
    pthread_mutex_unlock(&call->lock);
    return request;
}
void celox_dpi_end(long long handle) {
    invocation *call = lookup(handle);
    if (!call) return;
    if (call->started) {
        pthread_mutex_lock(&call->lock);
        call->stop = 1;
        pthread_cond_signal(&call->turn);
        pthread_mutex_unlock(&call->lock);
        pthread_join(call->worker, NULL);
    }
    invocation **link = &active;
    while (*link != call) link = &(*link)->next;
    *link = call->next;
    pthread_cond_destroy(&call->turn);
    pthread_mutex_destroy(&call->lock);
    free(call->arguments);
    free(call);
}
void celox_dpi_cleanup(void) {
    while (active) celox_dpi_end(active->handle);
}
