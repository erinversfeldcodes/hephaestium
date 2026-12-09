"""A counter shared by threads."""
import threading

count = 0
lock = threading.Lock()


def add(n):
    global count
    count = count + n


def reset():
    global count
    with lock:
        count = 0
