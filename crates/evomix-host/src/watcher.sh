# Leads the process group of an agent, and removes the agent once standard input ends. The host closes
# it to stop the agent. It also ends when the host dies, however that happens. Standard input is a
# socket, so that the script can tell the host when the agent may start, and the host can answer with
# the agent's process number.
#
# Standard output is a copy of the agent's input, and standard error a copy of the other end of its
# output. Without them an agent notices when the host dies, and can exit before its children are known.
#
# MARK is a variable that the agent gets, and with it everything that it starts. Only a program that
# drops its environment is without it, or on macOS one that writes its title over it.
#
# Exits with 0 when nothing is left of the agent.
exec 3>&2 2>/dev/null
# A signal to the whole group is meant for the agent.
trap '' HUP INT TERM

# Prints the number and the start time of every living process of the agent: the group, those that
# are known or marked, and all of their children, even in groups and sessions of their own. The start
# time tells a known process from another one that got its number later.
family() {
    { echo "$marked"; echo "$known"; ps -Ao pid=,ppid=,pgid=,stat=,lstart=; } | awk -v watcher=$$ '
        function add_children(set, id, found) {
            do {
                found = 0
                for (id in parent) if (!(id in set) && parent[id] in set) { set[id]; found = 1 }
            } while (found)
        }
        NF == 1 { marked[$1] }
        NF == 2 { known[$1] = $2 }
        NF > 2 && $4 !~ /^Z/ {
            parent[$1] = $2
            start[$1] = $5 $6 $7 $8 $9
            if ($3 == watcher || $1 in marked || known[$1] == start[$1]) family[$1]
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

# Prints the numbers of the marked processes. Only they lead to a program whose parent has ended and
# which has a session of its own.
find_marked() {
    if [ -r /proc/self/environ ]; then
        grep -lszx "$MARK" /proc/[0-9]*/environ | awk -F/ '{ print $3 }'
    else
        # ps prints the variables after the arguments, which may name the mark as well. It writes a line
        # break in either as \012, so that each process has one line.
        { ps -x -ww -o pid=,command=; echo; ps -x -E -ww -o pid=,command=; } | awk '
            !NF { with_variables = 1; next }
            { id = $1; sub(/^ *[0-9]+ /, "") }
            !with_variables { arguments[id] = $0; next }
            id in arguments && index($0, arguments[id]) == 1 &&
                index(substr($0, length(arguments[id]) + 1) " ", " " ENVIRON["MARK"] " ") { print id }'
    fi
}

# Brings what is known up to date, also with what only the mark leads to. This is slow on macOS.
look() {
    marked=$(find_marked)
    left=$(family)
    status=$?
    marked=
    [ $status = 0 ] && known=$left
}

# Ends the script as soon as nothing is left. Gives up after about two seconds.
wait_until_gone() {
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        if left=$(family); then
            known=$left
            [ -z "$known" ] && look && [ -z "$known" ] && exit 0
        fi
        sleep 0.1
    done
}

known=
marked=
family >/dev/null && command -v grep >/dev/null || exit 1
echo ready >&0
# The agent is also found by its number, because it may leave the group.
read -r agent
known=$(ps -o pid=,lstart= -p "$agent" | awk 'NR == 1 { print $1, $2 $3 $4 $5 $6 }')
read -r _
known=$(family)
exec >&-
wait_until_gone
for signal in TERM KILL; do
    look
    set -- $known
    while [ $# -gt 0 ]; do
        kill -$signal "$1"
        shift 2
    done
    wait_until_gone
done
exit 1
