---------- MODULE RSpaceDurableOwnerLock ----------
EXTENDS Naturals, Sequences

CONSTANT Fault

Faults == {"none", "fair-handoff", "late-registration", "early-notification",
           "silent-release", "notify-one", "suspend-while-holding"}
ASSUME Fault \in Faults

Actors == {"publisher", "checkpoint", "merge"}
Threads == {"publisher-thread", "runtime-thread", "first-worker", "second-worker"}
Scenarios == {"current-thread", "multi-thread"}
UseKinds == {"async", "blocking"}
Notifications == {"none", "all", "one", "permit"}
Phases == {"idle", "unregistered", "registered", "failed", "waiting",
           "holding", "suspended", "releasing", "done"}
Nobody == "nobody"

RuntimeThreads(s) ==
    IF s = "current-thread"
    THEN {"runtime-thread"}
    ELSE {"first-worker", "second-worker"}

VARIABLES scenario, holder, phase, uses, kind, home, occupant,
          registered, notified, permit, queue

vars == <<scenario, holder, phase, uses, kind, home, occupant,
          registered, notified, permit, queue>>

CurrentThreadInit ==
    /\ holder = "publisher"
    /\ phase = [a \in Actors |-> IF a = "publisher" THEN "holding" ELSE "idle"]
    /\ home = [a \in Actors |->
                 IF a = "publisher" THEN "publisher-thread" ELSE "runtime-thread"]
    /\ occupant = [t \in Threads |->
                     IF t = "publisher-thread" THEN "publisher" ELSE Nobody]

MultiThreadInit ==
    /\ holder = "merge"
    /\ phase = [a \in Actors |->
                  CASE a = "publisher" -> "done"
                    [] a = "merge" -> "holding"
                    [] OTHER -> "idle"]
    /\ home = [a \in Actors |->
                 CASE a = "publisher" -> "publisher-thread"
                   [] a = "merge" -> "first-worker"
                   [] OTHER -> "second-worker"]
    /\ occupant = [t \in Threads |->
                     IF t = "first-worker" THEN "merge" ELSE Nobody]

Init ==
    /\ scenario \in Scenarios
    /\ IF scenario = "current-thread" THEN CurrentThreadInit ELSE MultiThreadInit
    /\ uses = [a \in Actors |->
                 CASE a = "checkpoint" -> <<"async">>
                   [] a = "merge" -> <<"blocking">>
                   [] OTHER -> <<>>]
    /\ kind = [a \in Actors |-> IF a = "checkpoint" THEN "async" ELSE "blocking"]
    /\ registered = <<>>
    /\ notified = [a \in Actors |-> "none"]
    /\ permit = FALSE
    /\ queue = <<>>

CanStep(a) == occupant[home[a]] \in {a, Nobody}

Occupy(a) == occupant' = [occupant EXCEPT ![home[a]] = a]

Vacate(a) == occupant' = [occupant EXCEPT ![home[a]] = Nobody]

ParkOrYield(a) == IF kind[a] = "async" THEN Vacate(a) ELSE Occupy(a)

AfterUse(a) == IF uses[a] = <<>> THEN "done" ELSE "idle"

KeepOrVacate(a) == IF AfterUse(a) = "done" THEN Vacate(a) ELSE UNCHANGED occupant

Remove(s, a) == SelectSeq(s, LAMBDA b : b # a)

Members(s) == {s[i] : i \in DOMAIN s}

WokenHome(woken, waker) ==
    [b \in Actors |->
        IF /\ b \in woken
           /\ kind[b] = "async"
           /\ phase[b] = "waiting"
           /\ home[waker] \in RuntimeThreads(scenario)
        THEN home[waker]
        ELSE home[b]]

NotifiedByAll ==
    [b \in Actors |-> IF b \in Members(registered) THEN "all" ELSE notified[b]]

Start(a) ==
    /\ phase[a] = "idle"
    /\ uses[a] # <<>>
    /\ CanStep(a)
    /\ phase' = [phase EXCEPT ![a] = "unregistered"]
    /\ kind' = [kind EXCEPT ![a] = Head(uses[a])]
    /\ uses' = [uses EXCEPT ![a] = Tail(uses[a])]
    /\ Occupy(a)
    /\ UNCHANGED <<scenario, holder, home, registered, notified, permit, queue>>

Register(a) ==
    /\ Fault \notin {"fair-handoff", "late-registration"}
    /\ phase[a] = "unregistered"
    /\ CanStep(a)
    /\ IF permit
       THEN /\ notified' = [notified EXCEPT ![a] = "permit"]
            /\ permit' = FALSE
            /\ UNCHANGED registered
       ELSE /\ registered' = Append(registered, a)
            /\ UNCHANGED <<notified, permit>>
    /\ phase' = [phase EXCEPT ![a] = "registered"]
    /\ Occupy(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, queue>>

Take(a) ==
    LET others == Remove(registered, a)
    IN  /\ holder' = a
        /\ phase' = [phase EXCEPT ![a] = "holding"]
        /\ IF notified[a] = "one" /\ others # <<>>
           THEN /\ registered' = Tail(others)
                /\ notified' = [notified EXCEPT ![a] = "none", ![Head(others)] = "one"]
                /\ home' = WokenHome({Head(others)}, a)
                /\ UNCHANGED permit
           ELSE /\ registered' = others
                /\ notified' = [notified EXCEPT ![a] = "none"]
                /\ permit' = (permit \/ notified[a] = "one")
                /\ UNCHANGED home

Try(a) ==
    /\ Fault \notin {"fair-handoff", "late-registration"}
    /\ phase[a] = "registered"
    /\ CanStep(a)
    /\ IF holder = Nobody
       THEN /\ Take(a)
            /\ Occupy(a)
       ELSE /\ phase' = [phase EXCEPT ![a] = "waiting"]
            /\ ParkOrYield(a)
            /\ UNCHANGED <<holder, registered, notified, permit, home>>
    /\ UNCHANGED <<scenario, uses, kind, queue>>

Wake(a) ==
    /\ Fault # "fair-handoff"
    /\ phase[a] = "waiting"
    /\ notified[a] # "none"
    /\ CanStep(a)
    /\ notified' = [notified EXCEPT ![a] = "none"]
    /\ phase' = [phase EXCEPT ![a] = "unregistered"]
    /\ Occupy(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, registered, permit, queue>>

Release(a) ==
    /\ Fault \notin {"fair-handoff", "early-notification"}
    /\ phase[a] = "holding"
    /\ CanStep(a)
    /\ holder' = Nobody
    /\ phase' = [phase EXCEPT ![a] = "releasing"]
    /\ UNCHANGED <<scenario, uses, kind, home, occupant, registered, notified,
                   permit, queue>>

NotifyAll(a) ==
    /\ Fault \in {"none", "late-registration", "suspend-while-holding"}
    /\ phase[a] = "releasing"
    /\ notified' = NotifiedByAll
    /\ home' = WokenHome(Members(registered), a)
    /\ registered' = <<>>
    /\ phase' = [phase EXCEPT ![a] = AfterUse(a)]
    /\ KeepOrVacate(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, permit, queue>>

FinishWithoutNotifying(a) ==
    /\ Fault = "silent-release"
    /\ phase[a] = "releasing"
    /\ phase' = [phase EXCEPT ![a] = AfterUse(a)]
    /\ KeepOrVacate(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, registered, notified,
                   permit, queue>>

NotifyOne(a) ==
    /\ Fault = "notify-one"
    /\ phase[a] = "releasing"
    /\ IF registered = <<>>
       THEN /\ permit' = TRUE
            /\ UNCHANGED <<registered, notified, home>>
       ELSE /\ notified' = [notified EXCEPT ![Head(registered)] = "one"]
            /\ home' = WokenHome({Head(registered)}, a)
            /\ registered' = Tail(registered)
            /\ UNCHANGED permit
    /\ phase' = [phase EXCEPT ![a] = AfterUse(a)]
    /\ KeepOrVacate(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, queue>>

NotifyBeforeRelease(a) ==
    /\ Fault = "early-notification"
    /\ phase[a] = "holding"
    /\ CanStep(a)
    /\ notified' = NotifiedByAll
    /\ home' = WokenHome(Members(registered), a)
    /\ registered' = <<>>
    /\ phase' = [phase EXCEPT ![a] = "releasing"]
    /\ UNCHANGED <<scenario, holder, uses, kind, occupant, permit, queue>>

ReleaseAfterNotifying(a) ==
    /\ Fault = "early-notification"
    /\ phase[a] = "releasing"
    /\ holder' = Nobody
    /\ phase' = [phase EXCEPT ![a] = AfterUse(a)]
    /\ KeepOrVacate(a)
    /\ UNCHANGED <<scenario, uses, kind, home, registered, notified, permit, queue>>

TryBeforeRegistering(a) ==
    /\ Fault = "late-registration"
    /\ phase[a] = "unregistered"
    /\ CanStep(a)
    /\ IF holder = Nobody
       THEN /\ holder' = a
            /\ phase' = [phase EXCEPT ![a] = "holding"]
       ELSE /\ phase' = [phase EXCEPT ![a] = "failed"]
            /\ UNCHANGED holder
    /\ Occupy(a)
    /\ UNCHANGED <<scenario, uses, kind, home, registered, notified, permit, queue>>

RegisterAfterFailing(a) ==
    /\ Fault = "late-registration"
    /\ phase[a] = "failed"
    /\ CanStep(a)
    /\ registered' = Append(registered, a)
    /\ phase' = [phase EXCEPT ![a] = "waiting"]
    /\ ParkOrYield(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, notified, permit, queue>>

AcquireFairly(a) ==
    /\ Fault = "fair-handoff"
    /\ phase[a] = "unregistered"
    /\ CanStep(a)
    /\ IF holder = Nobody /\ queue = <<>>
       THEN /\ holder' = a
            /\ phase' = [phase EXCEPT ![a] = "holding"]
            /\ Occupy(a)
            /\ UNCHANGED queue
       ELSE /\ queue' = Append(queue, a)
            /\ phase' = [phase EXCEPT ![a] = "waiting"]
            /\ ParkOrYield(a)
            /\ UNCHANGED holder
    /\ UNCHANGED <<scenario, uses, kind, home, registered, notified, permit>>

ResumeHandedOwner(a) ==
    /\ Fault = "fair-handoff"
    /\ phase[a] = "waiting"
    /\ holder = a
    /\ CanStep(a)
    /\ phase' = [phase EXCEPT ![a] = "holding"]
    /\ Occupy(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, registered, notified,
                   permit, queue>>

HandOffOnRelease(a) ==
    /\ Fault = "fair-handoff"
    /\ phase[a] = "holding"
    /\ CanStep(a)
    /\ IF queue = <<>>
       THEN /\ holder' = Nobody
            /\ UNCHANGED <<queue, home>>
       ELSE /\ holder' = Head(queue)
            /\ queue' = Tail(queue)
            /\ home' = WokenHome({Head(queue)}, a)
    /\ phase' = [phase EXCEPT ![a] = AfterUse(a)]
    /\ KeepOrVacate(a)
    /\ UNCHANGED <<scenario, uses, kind, registered, notified, permit>>

SuspendWhileHolding(a) ==
    /\ Fault = "suspend-while-holding"
    /\ phase[a] = "holding"
    /\ kind[a] = "async"
    /\ phase' = [phase EXCEPT ![a] = "suspended"]
    /\ Vacate(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, registered, notified,
                   permit, queue>>

ResumeHolding(a) ==
    /\ Fault = "suspend-while-holding"
    /\ phase[a] = "suspended"
    /\ CanStep(a)
    /\ phase' = [phase EXCEPT ![a] = "holding"]
    /\ Occupy(a)
    /\ UNCHANGED <<scenario, holder, uses, kind, home, registered, notified,
                   permit, queue>>

Step(a) ==
    \/ Start(a)
    \/ Register(a)
    \/ Try(a)
    \/ Wake(a)
    \/ Release(a)
    \/ NotifyAll(a)
    \/ FinishWithoutNotifying(a)
    \/ NotifyOne(a)
    \/ NotifyBeforeRelease(a)
    \/ ReleaseAfterNotifying(a)
    \/ TryBeforeRegistering(a)
    \/ RegisterAfterFailing(a)
    \/ AcquireFairly(a)
    \/ ResumeHandedOwner(a)
    \/ HandOffOnRelease(a)
    \/ SuspendWhileHolding(a)
    \/ ResumeHolding(a)

Terminated == \A a \in Actors : phase[a] = "done"

Finished == Terminated /\ UNCHANGED vars

Next == (\E a \in Actors : Step(a)) \/ Finished

Spec == Init /\ [][Next]_vars /\ \A a \in Actors : WF_vars(Step(a))

TypeOK ==
    /\ scenario \in Scenarios
    /\ holder \in Actors \cup {Nobody}
    /\ phase \in [Actors -> Phases]
    /\ DOMAIN uses = Actors
    /\ \A a \in Actors : uses[a] \in Seq(UseKinds)
    /\ kind \in [Actors -> UseKinds]
    /\ home \in [Actors -> Threads]
    /\ occupant \in [Threads -> Actors \cup {Nobody}]
    /\ registered \in Seq(Actors)
    /\ notified \in [Actors -> Notifications]
    /\ permit \in BOOLEAN
    /\ queue \in Seq(Actors)
    /\ \A a \in Actors : phase[a] = "holding" => holder = a

HolderTookTheLockItself ==
    holder # Nobody => phase[holder] \in {"holding", "suspended", "releasing"}

HolderRuns == holder # Nobody => occupant[home[holder]] = holder

NoLostWakeup ==
    (holder = Nobody /\ \A b \in Actors : phase[b] # "releasing")
        => \A a \in Actors : phase[a] = "waiting" => notified[a] # "none"

EveryUseCompletes == <>Terminated
====
