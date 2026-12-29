# Leads the process group of an agent, and removes the agent once standard input ends. The host closes
# it to stop the agent. It also ends when the host dies, however that happens. Standard input is a
# socket, so that the script can tell the host when the agent may start.
#
# Standard output is a copy of the agent's input, and standard error a copy of the other end of its
# output. Without them an agent notices when the host dies, and can exit before its children are known.
#
# Exits with 0 when nothing is left of the agent.
exec 3>&2 2>/dev/null
# A signal to the whole group is meant for the agent.
trap '' HUP INT TERM

# Prints the number and the start time of every living process of the agent: the group, those that
# are known, and all of their children, even in groups and sessions of their own. The start time
# tells a known process from another one that got its number later.
family() {
    { echo "$known"; ps -Ao pid=,ppid=,pgid=,stat=,lstart=; } | awk -v watcher=$$ '
        function add_children(set, id, found) {
            do {
                found = 0
                for (id in parent) if (!(id in set) && parent[id] in set) { set[id]; found = 1 }
            } while (found)
        }
        NF == 2 { known[$1] = $2 }
        NF > 2 && $4 !~ /^Z/ {
            parent[$1] = $2
            start[$1] = $5 $6 $7 $8 $9
            if ($3 == watcher || known[$1] == start[$1]) family[$1]
        }
        END {
            if (!(watcher in parent)) exit 1
            own[watcher]
            add_children(own)
            for (id in own) delete family[id]
            add_children(family)
            for (id in family) print id, start[id]
        }'
}

# Ends the script as soon as nothing is left. Gives up after about two seconds.
wait_until_gone() {
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        if left=$(family); then
            known=$left
            [ -z "$known" ] && exit 0
        fi
        sleep 0.1
    done
}

known=
family >/dev/null || exit 1
echo ready >&0
read -r _
known=$(family)
exec >&-
wait_until_gone
for signal in TERM KILL; do
    set -- $known
    while [ $# -gt 0 ]; do
        kill -$signal "$1"
        shift 2
    done
    wait_until_gone
done
exit 1
