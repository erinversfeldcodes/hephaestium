def index_document(profile):
    """The search document built from a profile row."""
    return {"id": profile["id"], "name": profile["name"], "email": profile["email"]}


def remove_document(profile_id):
    SEARCH.delete(profile_id)
