def erase_user(db, user_id):
    db.execute("DELETE FROM sessions WHERE profile_id = %s", (user_id,))
    db.execute("DELETE FROM profiles WHERE id = %s", (user_id,))
