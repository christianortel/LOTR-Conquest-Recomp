-- Stand-in for a creature's animations: one state in which it obeys the player's
-- movement keys (allowed to walk, at full speed).
AnimTableName = "TestAnims"
AnimTable = { idle = "testidle" }
AnimationGraph = {
    Result = "Legs",
    Legs = { Type = 2, Name = "Legs", StateMachine = {
        Name = "Legs", DefaultState = "Walk",
        Walk = {
            Animation = { Name = "idle", Looping = true },
            Actions = { OnEnter = { { { "$a5334c08" }, { "$c4109ead", 1.0 } } } },
        },
    } },
}
