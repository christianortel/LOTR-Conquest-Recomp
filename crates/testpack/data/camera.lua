-- Stand-in for the player's camera. As soon as the player has a creature (event
-- ff28f378), the states of that creature's own camera script take over.
CamStates = { DefaultState = "Start", States = { DefaultState = "Start",
    Start = { Transitions = { { TargetState = "Follow", Conditions = { { "$099704e2", "$ff28f378", true } } } }, OnEnter = {}, OnExit = {} },
    Follow = { Transitions = {}, OnEnter = { { "$fb22f548", "TestCam", 0.0, "$52f57f74", true, true } }, OnExit = {} },
} }
