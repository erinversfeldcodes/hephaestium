---
name: refine
description: Turn a request into one clear ticket by asking one question at a time, and propose the ticket with a Do and a Done-when for a person to approve. Use when a person gives a request that is not yet a ticket, such as "make the reset spec stable" or "add an export", and wants it made specific enough for someone else to build and to check.
---

# refine

A request is clear enough to become a ticket when a stranger could build it
and could tell whether it was built. The method is to find what is missing and
ask for it, one question at a time, and then write the ticket. The conventions
in [the skills README](../README.md) apply.

This skill makes a ticket. It does not start work on it: whether the work may
begin is for a person to say, after reading the ticket, and nothing here asks
for that or arranges it. Do not propose labels.

## Steps

1. **Read the request and what the repository already says.** Look at what the
   request touches before you ask anything: the components involved
   (`manifest:components`), the stories it would serve (`manifest:docs.stories`),
   the decisions already made (`manifest:docs.decisions`) and what the product
   has ruled out (`manifest:docs.goals`). A question the repository answers is
   never asked.

2. **Find the one thing that most changes the ticket.** It is usually one of:
   what outcome would show the work is done; who or what is affected; where the
   work stops; or how a behaviour will be proven when the obvious test is the
   wrong tool. Pick the single question whose answer most reduces what you do
   not know. Ask only that one.

3. **Ask it, with the answer you would choose.** One question, in plain words,
   followed by the default you recommend and why, so the person can answer "yes"
   or correct you. Then stop and wait for the answer. Do not ask a second
   question in the same turn, and do not list options to choose between without
   saying which you would choose.

4. **Take the answer and go back to step 2.** Ask again only while something
   that changes the ticket is still unknown. Stop asking when a stranger could
   build the ticket from what you have. A request that was already clear needs no
   questions at all.

5. **Write the ticket.** A short title that names the change. Then:
   - **Do**: what is to be built or changed, in terms of the behaviour a person
     can see, and where it stops. What is out of scope, when that is not obvious.
   - **Done when**: a list of observable conditions, each one something a
     person or a check can see to be true or false. How each is proven, when the
     way is not the obvious one.

   A condition that cannot be seen to be true or false is not a condition:
   rewrite it until it can, or ask about it.

6. **Present it for approval.** The person reads the ticket and says whether to
   create it. Until they say so, nothing is created.

## Rules

- **One question at a time.** Never a questionnaire.
- **Investigate before asking.** A question the repository answers wastes a
  person's turn.
- **Every question carries the answer you would choose.**
- **Surface, do not bury.** If what you find contradicts the request, because the
  thing already exists or a decision rules it out, say so before writing anything.
- **One concern per ticket.** A second concern found on the way is named as work
  to follow, not folded in.
- **Never start the work.** Making the ticket and approving it for work are two
  decisions, and the second is a person's.
