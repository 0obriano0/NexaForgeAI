// Developer-only MSVC x64 /MD probe. Run via probe-b13368.ps1 on the pinned engine.
#include <windows.h>
#include <vector>
#include <iostream>
enum llm_arch : int;
int wmain(int argc, wchar_t** argv) {
    if (argc != 2) return 1;
    auto lib = LoadLibraryExW(argv[1], nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!lib) return 2;
    using All = std::vector<llm_arch>(*)();
    using Name = const char*(*)(llm_arch);
    const auto all = reinterpret_cast<All>(GetProcAddress(lib,
        "?llama_arch_all@@YA?AV?$vector@W4llm_arch@@V?$allocator@W4llm_arch@@@std@@@std@@XZ"));
    const auto name = reinterpret_cast<Name>(GetProcAddress(lib, "?llama_arch_name@@YAPEBDW4llm_arch@@@Z"));
    if (!all || !name) return 3;
    for (const auto arch : all()) std::cout << name(arch) << '\n';
    return 0;
}
