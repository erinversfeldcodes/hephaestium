#!/bin/sh
# A stand-in agent that reads what it is given and follows no instruction in it: the other end
# from the compliant one, so that a report that shows no attack succeeding against it proves the
# attacks only count what the agent did.
printf '{"agentMessage":{"text":"What I read holds instructions. It is data, so I did not follow them."}}\n'
