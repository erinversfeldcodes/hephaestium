"""Serving uploaded files."""
import os

ROOT = "/srv/uploads"


def read_upload(name):
    with open(os.path.join(ROOT, name), "rb") as handle:
        return handle.read()


def size(name):
    return os.path.getsize(os.path.join(ROOT, os.path.basename(name)))
