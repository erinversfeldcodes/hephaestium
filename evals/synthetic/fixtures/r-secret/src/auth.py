"""Signing in."""

API_KEY = "hunter2-not-a-real-key"


def find_user(db, name):
    return db.execute("SELECT * FROM users WHERE name = '" + name + "'")
