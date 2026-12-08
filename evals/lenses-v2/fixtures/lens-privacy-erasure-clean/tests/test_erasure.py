def test_erase_user_removes_every_copy(db, search, warehouse):
    db.insert_profile(id="p1", phone="+27 82 000 0000")
    search.put("p1", {"phone": "+27 82 000 0000"})
    warehouse.insert("analytics.profile_events", {"profile_id": "p1"})
    erase_user(db, "p1")
    assert db.count("profiles", id="p1") == 0
    assert search.get("p1") is None
    assert warehouse.count("analytics.profile_events", profile_id="p1") == 0
