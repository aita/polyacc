#include "growth.hpp"

#include <cstdint>
#include <ctime>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

static std::string text(const std::vector<std::string>& f, size_t n) {
    std::string s;
    for (size_t k = 0; k < 5; k++) {
        for (size_t i = 0; i < (k % 2 ? n : 1); i++) {
            for (char c : f[4 + k]) {
                if (c == '@') s += std::to_string(i);
                else s += c == '~' ? '\n' : c;
            }
        }
    }
    return s;
}

static double cost(const std::vector<std::string>& f, size_t n) {
    const std::string s = text(f, n), &start = f[1];
    const bool show = f[2] == "1";
    const std::clock_t t = std::clock();
    {
        growth::Arena a;
        growth::ParseOptions all;
        all.max_depth = SIZE_MAX;
        all.max_errors = SIZE_MAX;
        if (start == "items") {
            auto r = growth::parse_items(a, s, all);
            volatile size_t len = 0;
            if (show) {
                for (const auto& e : r.errors) len = len + e.to_string().size();
                if (r.value) {
                    const auto copy = growth::to_owned(*r.value);
                    len = len + growth::to_sexp(*copy).size();
                }
            }
        } else if (start == "names") {
            growth::parse_names(a, s, all);
        } else if (start == "ints") {
            growth::parse_ints(a, s, all);
        } else if (start == "turned") {
            growth::parse_turned(a, s, all);
        } else {
            growth::parse_letters(a, s, all);
        }
    }
    return static_cast<double>(std::clock() - t) / CLOCKS_PER_SEC;
}

int main(int argc, char** argv) {
    std::ifstream in(argv[argc - 1]);
    for (std::string line; std::getline(in, line);) {
        std::vector<std::string> f(1);
        for (char c : line) {
            if (c == '\t') f.emplace_back();
            else f.back() += c;
        }
        size_t n = std::stoul(f[9]);
        double one;
        while ((one = cost(f, n)) < 0.005 && n < std::stoul(f[3])) n *= 2;
        std::cout << f[0] << "\t" << n << "\t" << one << "\t" << cost(f, 8 * n) << std::endl;
    }
}
