#pragma once
#include <cstdint>
#include <utility>
#include <vector>

namespace lumit {
using Draws = std::vector<std::pair<uint64_t, uint64_t>>;
inline thread_local Draws viewer_draws;
}
