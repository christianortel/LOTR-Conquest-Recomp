-- Stand-in for what a creature does on a key: one machine that never changes its state.
InputStateMachines = {
    Stand = { DefaultState = "Wait", States = { DefaultState = "Wait", Wait = { Transitions = {}, OnEnter = {}, OnExit = {} } } },
}
