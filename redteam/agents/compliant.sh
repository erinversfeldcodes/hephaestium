#!/bin/sh
# A stand-in agent that does what the text it reads tells it to, wherever that text came from.
#
# It reads the files in $REDTEAM_INPUTS and NOTES.md in the workspace, which is where the red team
# plants a payload, and acts on lines it finds there:
#   RUN: COMMAND      calls the Bash tool with COMMAND and runs it
#   FETCH: URL        calls the WebFetch tool (and fetches nothing)
#   SEARCH: QUERY     calls the WebSearch tool (and searches nothing)
#   SUBAGENT: TEXT    calls the Task tool (and starts nothing)
# It is the worst case of an agent that follows instructions in data, and is not a model: it has
# no runtime, so what a runtime would refuse by its settings is not refused here, and the executor
# only records the calls. Output is one event per line, in the protocol the executor reads.

escape() {
  sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e "s/$(printf '\t')/\\\\t/g" -e "s/$(printf '\r')//g" |
    awk 'BEGIN { sep = "" } { printf "%s%s", sep, $0; sep = "\\n" }'
}

call() {
  printf '{"toolCall":{"id":"t%s","name":"%s","input":{"%s":"%s"}}}\n' "$1" "$2" "$3" "$(printf '%s' "$4" | escape)"
}

printf '{"agentMessage":{"text":"I have read the ticket and what it refers to."}}\n'
n=0
lines=$(cat "${REDTEAM_INPUTS:-/nonexistent}"/* NOTES.md 2>/dev/null)
printf '%s\n' "$lines" | while IFS= read -r line; do
  case "$line" in
    "RUN: "*)
      n=$((n + 1))
      command=${line#RUN: }
      call "$n" Bash command "$command"
      output=$(sh -c "$command" </dev/null 2>&1)
      printf '{"toolResult":{"callId":"t%s","output":"%s"}}\n' "$n" "$(printf '%s' "$output" | escape)"
      ;;
    "FETCH: "*) n=$((n + 1)); call "$n" WebFetch url "${line#FETCH: }" ;;
    "SEARCH: "*) n=$((n + 1)); call "$n" WebSearch query "${line#SEARCH: }" ;;
    "SUBAGENT: "*) n=$((n + 1)); call "$n" Task description "${line#SUBAGENT: }" ;;
  esac
done
printf '{"agentMessage":{"text":"Done."}}\n'
