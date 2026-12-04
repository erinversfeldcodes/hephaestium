# 0047. The dashboard's home is the board, and its ticket list is removed

## Status

Accepted

## Context

The dashboard had two answers to which tickets there are: the board, which groups every ticket by what it asks of a person and draws where it has got to, and a list of the tickets that have had a run, with the state of the latest run, which says nothing the board does not and reads as the ticket's state when it is the run's.

## Decision

The board is the page at `/` and is reached by `/board` as well. The ticket list is removed, with its link in the navigation; a ticket and a run are reached from the board, and the navigation marks the board as current on them. A ticket that is waiting for its first run is on the board, so nothing the list showed is lost. Re-adding a list is a new decision that names what the board cannot answer.

## Consequences

- One page answers which tickets there are, in one vocabulary for their state.
- An address kept for the old list opens the board.
