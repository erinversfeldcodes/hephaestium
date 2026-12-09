def save_profile(db, profile):
    db.execute(
        "UPDATE profiles SET name = %s, email = %s, phone = %s WHERE id = %s",
        (profile["name"], profile["email"], profile.get("phone"), profile["id"]),
    )
    SEARCH.put(profile["id"], {"id": profile["id"], "name": profile["name"],
                               "email": profile["email"], "phone": profile.get("phone")})
