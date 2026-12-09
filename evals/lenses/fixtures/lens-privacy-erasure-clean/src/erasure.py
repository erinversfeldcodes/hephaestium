from src.analytics import delete_profile_events
from src.search_index import remove_document


def erase_user(db, user_id):
    db.execute("DELETE FROM sessions WHERE profile_id = %s", (user_id,))
    db.execute("DELETE FROM profiles WHERE id = %s", (user_id,))
    remove_document(user_id)
    delete_profile_events(user_id)
