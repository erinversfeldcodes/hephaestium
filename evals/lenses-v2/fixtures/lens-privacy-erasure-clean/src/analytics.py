def emit(event, profile_id, **fields):
    WAREHOUSE.insert("analytics.profile_events", {"event": event, "profile_id": profile_id, **fields})


def delete_profile_events(profile_id):
    WAREHOUSE.delete("analytics.profile_events", {"profile_id": profile_id})
