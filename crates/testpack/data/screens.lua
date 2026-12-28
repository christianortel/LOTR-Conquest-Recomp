-- Stand-in for UILegal.lua and UIShell.lua: shows whichever screen the game asks for.
local Screens, MENUS = { SCREENS }, IS_MENU
local function follow(own)
    local t = {}
    for _, name in ipairs(Screens) do
        if name ~= own then
            t[#t + 1] = { TargetState = name, Conditions = { { "$c6bb9883", "$73d9a31b", name } } }
        end
    end
    return t
end
local function state(name)
    return {
        Transitions = follow(name),
        OnEnter = { { "$5a5d4cc1", "$97e40e76", name } },
        OnExit = { { "$5a5d4cc1", "$71325a6b", name } },
    }
end
UI = { DefaultState = "Root", States = { DefaultState = "Root", Root = state("Root") } }
-- Leaving the menus' root screen makes the game choose the first menu. In the
-- legal part the root screen shows the films and goes on by itself.
if MENUS then
    local enter = UI.States.Root.OnEnter
    enter[#enter + 1] = { "$5a5d4cc1", "$0cbf7ff6", "Root" }
end
-- Every other screen is started and stopped, which also shows and hides it.
-- (The main menu makes the player when it is started.)
for _, name in ipairs(Screens) do
    local s = state(name)
    s.OnEnter[2] = { "$5a5d4cc1", "$0cbf7ff6", name }
    s.OnExit = { { "$5a5d4cc1", "$37e3174f", name } }
    UI.States[name] = s
end
