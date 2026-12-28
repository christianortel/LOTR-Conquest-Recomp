-- Stand-in: what the engine expects to exist before it loads its first module.
SYSTEM_MODULES = {}
function metaSearch(t, k)
    local parent = rawget(t, "parent")
    if parent ~= nil and parent ~= t then
        local v = parent[k]
        if v ~= nil then return v end
    end
    return _G[k]
end
MODULESMETATABLE = { __index = _G }
