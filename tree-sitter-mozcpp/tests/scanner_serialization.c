#include <stdio.h>
#include <string.h>
#include <wchar.h>

#include "../src/tree_sitter/alloc.h"
#include "../src/tree_sitter/parser.h"

/* The upstream scanner limit is the C++ raw-string delimiter limit (16 characters). */
enum { MAX_DELIMITER_LENGTH = 16 };

void *tree_sitter_mozcpp_external_scanner_create(void);
void tree_sitter_mozcpp_external_scanner_destroy(void *);
unsigned tree_sitter_mozcpp_external_scanner_serialize(void *, char *);
void tree_sitter_mozcpp_external_scanner_deserialize(void *, const char *, unsigned);

static int check(bool condition, const char *message) {
    if (!condition) {
        fprintf(stderr, "%s\n", message);
        return 1;
    }
    return 0;
}

static unsigned serialize(void *scanner, char *buffer) {
    memset(buffer, 0, TREE_SITTER_SERIALIZATION_BUFFER_SIZE);
    return tree_sitter_mozcpp_external_scanner_serialize(scanner, buffer);
}

static int test_round_trip(const wchar_t *delimiter, size_t length) {
    void *scanner = tree_sitter_mozcpp_external_scanner_create();
    void *restored = tree_sitter_mozcpp_external_scanner_create();
    char state[TREE_SITTER_SERIALIZATION_BUFFER_SIZE];
    char round_trip[TREE_SITTER_SERIALIZATION_BUFFER_SIZE];
    unsigned expected_length = (unsigned)(length * sizeof(wchar_t));

    tree_sitter_mozcpp_external_scanner_deserialize(scanner, (const char *)delimiter, expected_length);
    unsigned state_length = serialize(scanner, state);
    int failed = check(state_length == expected_length, "serialized delimiter length changed");
    if (state_length == expected_length && expected_length > 0) {
        failed |= check(memcmp(state, delimiter, expected_length) == 0, "serialized delimiter changed");
    }

    tree_sitter_mozcpp_external_scanner_deserialize(restored, state, state_length);
    unsigned round_trip_length = serialize(restored, round_trip);
    failed |= check(round_trip_length == state_length, "round-trip delimiter length changed");
    if (round_trip_length == state_length && state_length > 0) {
        failed |= check(memcmp(round_trip, state, state_length) == 0, "round-trip delimiter changed");
    }

    tree_sitter_mozcpp_external_scanner_destroy(scanner);
    tree_sitter_mozcpp_external_scanner_destroy(restored);
    return failed;
}

static int test_reset(const char *input, unsigned length) {
    void *scanner = tree_sitter_mozcpp_external_scanner_create();
    const wchar_t delimiter[] = L"prior";
    char state[TREE_SITTER_SERIALIZATION_BUFFER_SIZE];

    tree_sitter_mozcpp_external_scanner_deserialize(scanner, (const char *)delimiter, 5 * sizeof(wchar_t));
    unsigned seeded_length = serialize(scanner, state);
    int failed = check(seeded_length == 5 * sizeof(wchar_t), "valid delimiter setup failed");
    tree_sitter_mozcpp_external_scanner_deserialize(scanner, input, length);
    failed |= check(serialize(scanner, state) == 0, "rejected state did not reset the delimiter");

    tree_sitter_mozcpp_external_scanner_destroy(scanner);
    return failed;
}

int main(void) {
    const wchar_t empty[] = L"";
    const wchar_t minimum[] = L"x";
    wchar_t maximum[MAX_DELIMITER_LENGTH];
    for (size_t i = 0; i < MAX_DELIMITER_LENGTH; ++i) {
        maximum[i] = L'a' + (wchar_t)(i % 26);
    }

    int failed = 0;
    failed |= test_round_trip(empty, 0);
    failed |= test_round_trip(minimum, 1);
    failed |= test_round_trip(maximum, MAX_DELIMITER_LENGTH);
    failed |= test_reset(NULL, 0);
    if (sizeof(wchar_t) > 1) {
        const wchar_t partial[] = L"xy";
        failed |= test_reset((const char *)partial, sizeof(wchar_t) + 1);
    }

    if (failed) {
        return 1;
    }
    puts("Mozcpp scanner serialization tests passed");
    return 0;
}
