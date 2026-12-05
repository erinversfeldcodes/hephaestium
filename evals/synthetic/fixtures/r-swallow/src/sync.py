"""Copying records to a remote store."""


def push(remote, records):
    sent = 0
    for record in records:
        try:
            remote.put(record)
            sent += 1
        except Exception:
            pass
    return sent
