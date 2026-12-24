// Inputs made to take much time.
#include "hostile.hpp"

#include <cstdint>
#include <cstdio>
#include <string>
#include <unordered_map>
#include <vector>

#define CHECK(cond)                                                                       \
    do {                                                                                  \
        if (!(cond)) {                                                                    \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__, __LINE__, #cond); \
            return 1;                                                                     \
        }                                                                                 \
    } while (0)

int main() {
    // Multiples of the number of buckets are in one bucket with std::hash<int64_t>
    const int64_t n = 20000;
    std::unordered_map<int64_t, int64_t> like;
    for (int64_t i = 0; i < n; i++) like[i] = i;
    const size_t buckets = like.bucket_count();
    std::vector<bool> seen(buckets);
    size_t used = 0;
    std::string text;
    for (int64_t i = 0; i < n; i++) {
        int64_t k = i * static_cast<int64_t>(buckets);
        size_t b = hostile::TyHash()(k) % buckets;
        used += !seen[b];
        seen[b] = true;
        text += std::to_string(k) + " ";
    }
    CHECK(used > static_cast<size_t>(n) / 2);
    CHECK(hostile::TyHash()(std::string_view("a")) != hostile::TyHash()(std::string_view("b")));
    hostile::Arena arena;
    auto r = hostile::parse_ints(arena, text).into_result();
    CHECK(r && r->size() == static_cast<size_t>(n) && r->get(3 * static_cast<int64_t>(buckets)) == 1);
    // The bindings are in the order of the keys, whatever the hash function
    int64_t i = 0;
    for (const auto& [k, v] : r->entries()) CHECK(k == i++ * static_cast<int64_t>(buckets) && v == 1);
    // More errors than a parse finds by default
    text.clear();
    for (int k = 0; k < 20000; k++) text += "+;a;a;";
    hostile::ParseOptions all;
    CHECK(hostile::parse_items(arena, text).errors.size() == 100);
    all.max_errors = SIZE_MAX;
    CHECK(hostile::parse_items(arena, text, all).errors.size() >= 20000);
    return 0;
}
