// Imported C subroutines retain their stack while the caller dispatches an
// export in SV. Only one side runs at a time, including across nested calls.
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "sv_dpi.h"
#include "celox_dpi_array.h"

typedef struct dpi_user_data {
    struct dpi_user_data *next;
    void *key, *value;
} dpi_user_data;

typedef struct dpi_scope {
    struct dpi_scope *next;
    dpi_user_data *data;
    int id, declaration;
    int32_t unit, precision;
    char name[];
} dpi_scope;

// SV registers the elaborated instances in its static initializers. Pointers
// stay stable until the simulation ends, even when another instance registers.
static dpi_scope *scopes;
static int32_t simulation_unit;

int celox_dpi_register(int declaration, const char *name, int unit,
                       int precision, int global_precision) {
    dpi_scope *s = calloc(1, sizeof(*s) + strlen(name) + 1);
    if (!s) return 0;
    strcpy(s->name, name);
    s->id = scopes ? scopes->id + 1 : 1;
    s->declaration = declaration;
    s->unit = unit;
    s->precision = precision;
    simulation_unit = global_precision;
    s->next = scopes;
    scopes = s;
    return s->id;
}

static dpi_scope *dpi_find_scope(svScope handle) {
    for (dpi_scope *s = scopes; s; s = s->next)
        if (s == handle) return s;
    return NULL;
}

typedef struct dpi_buffer {
    struct dpi_buffer *next;
    char data[];
} dpi_buffer;

typedef union dpi_value {
    uint64_t bits;
    void *pointer;
    const char *string;
    double real;
    float shortreal;
} dpi_value;

typedef struct dpi_invocation {
    struct dpi_invocation *next;
    long long handle;
    size_t argument_count, value_count;
    pthread_t worker;
    pthread_mutex_t lock;
    pthread_cond_t turn;
    int running, stop, started, request, entry;
    int disabled, acknowledged, failed, called_after_disable;
    size_t process;
    dpi_scope *scope;
    uint64_t ticks;
    const char *caller_file;
    int caller_line;
    dpi_value *arguments;
    dpi_value *callback;
    dpi_buffer *buffers;
} dpi_invocation;

// The scheduler thread owns the list. A worker only touches its own call.
static _Thread_local dpi_invocation *active;

// A suspended worker owns a native stack outside the SV memory image.
int celox_dpi_has_calls(void) { return active != NULL; }
static _Thread_local unsigned long long serial;
static _Thread_local size_t dpi_process = SIZE_MAX;

void celox_dpi_set_process(size_t process) { dpi_process = process; }

typedef struct { int scope; size_t count; int context, task; } dpi_signature;
static const dpi_signature entries[];
static const size_t entry_count;
static dpi_invocation *dpi_lookup(long long handle) {
    for (dpi_invocation *call = active; call; call = call->next)
        if (call->handle == handle) return call;
    return NULL;
}
static _Thread_local dpi_invocation *current;
static int dpi_invoke(dpi_invocation *call);

svScope svGetScope(void) { return current ? current->scope : NULL; }
svScope svSetScope(const svScope handle) {
    svScope previous = svGetScope();
    if (current) current->scope = dpi_find_scope(handle);
    return previous;
}
svScope svGetScopeFromName(const char *name) {
    if (!name) return NULL;
    for (dpi_scope *s = scopes; s; s = s->next) {
        const char *actual = s->name, *query = name;
        while (*actual && *query) {
            int actual_escaped = *actual == '\\';
            int query_escaped = *query == '\\';
            if (!actual_escaped && !query_escaped) {
                if (*actual != *query) break;
                ++actual;
                ++query;
                continue;
            }
            if (actual != s->name && actual[-1] != '.') break;
            // Escapes end at whitespace. A simple name may be escaped
            // too (5.6.1), but \a[0] and \a [0] name different objects.
            const char *space = " \t\n\r\f";
            const char *simple = "abcdefghijklmnopqrstuvwxyz"
                                 "ABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789$";
            const char *x = actual + actual_escaped, *y = query + query_escaped;
            size_t len = actual_escaped ? strcspn(x, space) : strspn(x, simple);
            size_t other = query_escaped ? strcspn(y, space) : strspn(y, simple);
            if (!len || len != other || memcmp(x, y, len) != 0) break;
            if (actual_escaped != query_escaped &&
                (*x == '$' || (*x >= '0' && *x <= '9')))
                break;
            actual = x + len;
            query = y + len;
            if (actual_escaped) actual += strspn(actual, space);
            if (query_escaped) query += strspn(query, space);
        }
        if (!*actual && !*query) return s;
    }
    return NULL;
}
const char *svGetNameFromScope(const svScope handle) {
    dpi_scope *s = dpi_find_scope(handle);
    return s ? s->name : NULL;
}

int svPutUserData(const svScope handle, void *key, void *data) {
    dpi_scope *s = dpi_find_scope(handle);
    if (!s || !key || !data) return -1;
    for (dpi_user_data *d = s->data; d; d = d->next)
        if (d->key == key) { d->value = data; return 0; }
    dpi_user_data *d = malloc(sizeof(*d));
    if (!d) return -1;
    *d = (dpi_user_data){ s->data, key, data };
    s->data = d;
    return 0;
}
void *svGetUserData(const svScope handle, void *key) {
    dpi_scope *s = dpi_find_scope(handle);
    if (!s) return NULL;
    for (dpi_user_data *d = s->data; d; d = d->next)
        if (d->key == key) return d->value;
    return NULL;
}
int svGetCallerInfo(const char **file, int *line) {
    if (!current || !current->caller_file || !file || !line) return 0;
    *file = current->caller_file;
    *line = current->caller_line;
    return 1;
}

int svGetTimeUnit(const svScope handle, int32_t *unit) {
    dpi_scope *s = dpi_find_scope(handle);
    if ((handle && !s) || !unit) return -1;
    *unit = s ? s->unit : simulation_unit;
    return 0;
}
int svGetTimePrecision(const svScope handle, int32_t *precision) {
    dpi_scope *s = dpi_find_scope(handle);
    if ((handle && !s) || !precision) return -1;
    *precision = s ? s->precision : simulation_unit;
    return 0;
}
static uint64_t dpi_scale(int32_t unit) {
    uint64_t factor = 1;
    for (int i = simulation_unit; i < unit; ++i) factor *= 10;
    return factor;
}
int svGetTime(const svScope handle, svTimeVal *time) {
    int32_t unit;
    if (!current || !time || svGetTimeUnit(handle, &unit)) return -1;
    uint64_t factor = dpi_scale(unit);
    if (time->type == sv_scaled_real_time) {
        time->real = (double)current->ticks / factor;
    } else if (time->type == sv_sim_time) {
        uint64_t t = current->ticks / factor;
        if (current->ticks % factor > (factor - 1) / 2) ++t;
        time->high = t >> 32;
        time->low = (uint32_t)t;
    } else return -1;
    return 0;
}

int svIsDisabledState(void) { return current && current->disabled; }
void svAckDisabledState(void) {
    if (current && current->disabled) current->acknowledged = 1;
}

static void dpi_handoff(dpi_invocation *call, int request) {
    call->request = request;
    call->running = 0;
    pthread_cond_signal(&call->turn);
}

static int dpi_callback(int request, int task, dpi_value *values, size_t count) {
    dpi_invocation *call = current;
    if (!call) return 1;
    if (call->disabled) call->called_after_disable = 1;
    if (call->disabled || !entries[call->entry].context || request <= 0 ||
        (task && !entries[call->entry].task)) {
        call->failed = 1;
        return 1;
    }
    pthread_mutex_lock(&call->lock);
    call->callback = values;
    call->value_count = count;
    dpi_handoff(call, request);
    while (!call->running && !call->stop)
        pthread_cond_wait(&call->turn, &call->lock);
    int stop = call->stop;
    pthread_mutex_unlock(&call->lock);
    if (stop) pthread_exit(NULL);
    return call->disabled;
}

static void *dpi_worker(void *arg) {
    dpi_invocation *call = current = arg;
    int status = dpi_invoke(call);
    // A disabled task must return 1. A disabled function must acknowledge
    // the disable before returning (IEEE 1800-2023 35.9).
    int ok = entries[call->entry].task ? status == call->disabled
             : status == 0 && (!call->disabled || call->acknowledged);
    pthread_mutex_lock(&call->lock);
    dpi_handoff(call, ok && !call->failed ? 0 : -1);
    pthread_mutex_unlock(&call->lock);
    return NULL;
}

static const char *dpi_copy_string(dpi_invocation *call, const char *s);

long long celox_dpi_begin(int entry, int instance, const char *file, int line) {
    if (entry < 0 || (size_t)entry >= entry_count) return 0;
    dpi_scope *s = scopes;
    while (s && s->id != instance) s = s->next;
    if (!s || s->declaration != entries[entry].scope) return 0;
    size_t count = entries[entry].count;
    dpi_invocation *call = calloc(1, sizeof(*call));
    if (!call) return 0;
    call->arguments = calloc(count, sizeof(*call->arguments));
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
    call->process = dpi_process;
    call->scope = entries[entry].context ? s : NULL;
    // The call area for this string is reused before the worker starts.
    if (entries[entry].context && file && *file && line > 0) {
        call->caller_file = dpi_copy_string(call, file);
        call->caller_line = line;
    }
    call->value_count = call->argument_count = count;
    do { call->handle = (long long)++serial; } while (!call->handle || dpi_lookup(call->handle));
    call->next = active;
    active = call;
    return call->handle;
}

// C strings and packed arrays must outlive the temporary storage of each
// SV import, including across nested callbacks on a suspended worker.
static void *dpi_copy_buffer(dpi_invocation *call, const void *data, size_t size) {
    dpi_buffer *b = malloc(sizeof(*b) + size);
    if (!b) { call->failed = 1; return NULL; }
    b->next = call->buffers;
    call->buffers = b;
    memcpy(b->data, data, size);
    return b->data;
}
static const char *dpi_copy_string(dpi_invocation *call, const char *s) {
    return s ? dpi_copy_buffer(call, s, strlen(s) + 1) : NULL;
}

static dpi_value *dpi_argument(dpi_invocation *call, int index) {
    return call && index >= 0 && (size_t)index < call->value_count ? &call->callback[index] : NULL;
}
long long celox_dpi_get(long long handle, int index) {
    dpi_value *a = dpi_argument(dpi_lookup(handle), index);
    return a ? a->bits : 0;
}
void celox_dpi_set(long long handle, int index, long long data) {
    dpi_value *a = dpi_argument(dpi_lookup(handle), index);
    if (a) a->bits = data;
}
svLogic celox_dpi_get_logic(long long handle, int index) {
    return celox_dpi_get(handle, index);
}
void celox_dpi_set_logic(long long handle, int index, svLogic data) {
    celox_dpi_set(handle, index, data);
}
const char *celox_dpi_get_string(long long handle, int index) {
    dpi_value *a = dpi_argument(dpi_lookup(handle), index);
    return a ? a->string : NULL;
}
void celox_dpi_set_string(long long handle, int index, const char *data) {
    dpi_invocation *call = dpi_lookup(handle);
    dpi_value *a = dpi_argument(call, index);
    if (a) a->string = dpi_copy_string(call, data);
}
void *celox_dpi_get_chandle(long long handle, int index) {
    dpi_value *a = dpi_argument(dpi_lookup(handle), index);
    return a ? a->pointer : NULL;
}
void celox_dpi_set_chandle(long long handle, int index, void *data) {
    dpi_value *a = dpi_argument(dpi_lookup(handle), index);
    if (a) a->pointer = data;
}
static void set_vector(long long handle, int index, const void *data, size_t size) {
    dpi_invocation *call = dpi_lookup(handle);
    dpi_value *a = dpi_argument(call, index);
    if (!a) return;
    if (call->started) memcpy(a->pointer, data, size);
    else a->pointer = dpi_copy_buffer(call, data, size);
}
static void get_vector(long long handle, int index, void *data, size_t size) {
    dpi_value *a = dpi_argument(dpi_lookup(handle), index);
    if (a && a->pointer) memcpy(data, a->pointer, size);
}

// An open-array handle points to the heap's dimension table followed by
// C-layout elements. The suspended frame owns a snapshot of both parts.
static void set_array(long long handle, int index, svOpenArrayHandle data) {
    set_vector(handle, index, data, dpi_header_bytes(data) + dpi_payload_bytes(data));
}
// Copy the pointed-to strings as well. The next call to an SV helper
// releases the strings backing the pointers in the original array.
static void copy_strings(long long handle, int index, int count, int open,
                         size_t stride, size_t offset, size_t length) {
    dpi_invocation *call = dpi_lookup(handle);
    dpi_value *a = dpi_argument(call, index);
    if (!a || !a->pointer) return;
    char *data = a->pointer;
    if (open) {
        count = (int)(dpi_payload_bytes(a->pointer) / stride);
        data = dpi_payload(a->pointer);
    }
    for (int i = 0; i < count; ++i) {
        const char **strings = (const char **)(data + i * stride + offset);
        for (size_t j = 0; j < length; ++j)
            strings[j] = dpi_copy_string(call, strings[j]);
    }
}
static void get_array(long long handle, int index, svOpenArrayHandle data) {
    dpi_invocation *call = dpi_lookup(handle);
    dpi_value *a = dpi_argument(call, index);
    if (!a || !a->pointer) return;
    size_t header = dpi_header_bytes(data);
    if (header != dpi_header_bytes(a->pointer) || memcmp(data, a->pointer, header)) {
        call->failed = 1;
        return;
    }
    size_t size = dpi_payload_bytes(data);
    if (size) memcpy(dpi_payload(data), dpi_payload(a->pointer), size);
}

int celox_dpi_scope(long long handle) {
    dpi_invocation *call = dpi_lookup(handle);
    return call && call->scope ? call->scope->id : 0;
}

int celox_dpi_step(long long handle, long long ticks) {
    dpi_invocation *call = dpi_lookup(handle);
    if (!call || (call->started && call->request <= 0) || call->failed) return -1;
    call->ticks = (uint64_t)ticks;
    pthread_mutex_lock(&call->lock);
    call->running = 1;
    if (!call->started) {
        if (pthread_create(&call->worker, NULL, dpi_worker, call)) {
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
    dpi_invocation *call = dpi_lookup(handle);
    if (!call) return;
    if (call->started) {
        pthread_mutex_lock(&call->lock);
        call->stop = 1;
        pthread_cond_signal(&call->turn);
        pthread_mutex_unlock(&call->lock);
        pthread_join(call->worker, NULL);
    }
    dpi_invocation **link = &active;
    while (*link != call) link = &(*link)->next;
    *link = call->next;
    pthread_cond_destroy(&call->turn);
    pthread_mutex_destroy(&call->lock);
    while (call->buffers) {
        dpi_buffer *b = call->buffers;
        call->buffers = b->next;
        free(b);
    }
    free(call->arguments);
    free(call);
}

static int dpi_disable(dpi_invocation *call, uint64_t ticks) {
    pthread_mutex_lock(&call->lock);
    call->ticks = ticks;
    call->disabled = call->running = 1;
    pthread_cond_signal(&call->turn);
    while (call->running) pthread_cond_wait(&call->turn, &call->lock);
    int status = call->called_after_disable ? 2 : call->request != 0;
    pthread_mutex_unlock(&call->lock);
    celox_dpi_end(call->handle);
    return status;
}

// A task called by an export can itself enter C again. A disable of
// that task must leave imports outside the task active (35.9).
uint64_t celox_dpi_current_call(size_t process) {
    for (dpi_invocation *call = active; call; call = call->next)
        if (call->process == process) return (uint64_t)call->handle;
    return 0;
}

// Unwind from the inside out. Each worker gets its chance to acknowledge
// the disable even if a nested import already failed. A process kill
// passes zero for keep, so it reaches the outermost import.
int celox_dpi_disable_process(size_t process, uint64_t keep, uint64_t ticks) {
    int failed = 0;
    for (dpi_invocation *call = active, *next; call; call = next) {
        next = call->next;
        if (call->process != process) continue;
        if ((uint64_t)call->handle == keep) break;
        if (call->request <= 0) continue;
        int status = dpi_disable(call, ticks);
        if (!failed) failed = status;
    }
    return failed;
}

void celox_dpi_cleanup(void) {
    while (active) celox_dpi_end(active->handle);
    while (scopes) {
        dpi_scope *s = scopes;
        scopes = s->next;
        while (s->data) {
            dpi_user_data *d = s->data;
            s->data = d->next;
            free(d);
        }
        free(s);
    }
}
