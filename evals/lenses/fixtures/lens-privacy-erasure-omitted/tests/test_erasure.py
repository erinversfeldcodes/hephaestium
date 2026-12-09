def test_erase_user_removes_the_profile_row(db):
    db.insert_profile(id="p1", phone="+27 82 000 0000")
    erase_user(db, "p1")
    assert db.count("profiles", id="p1") == 0
