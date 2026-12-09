# Bugs found during coverage work

- FIXED W13 . A served query with empty candidate pools should return an empty rejection. It returned Accepted with the cached epoch 0 selection. Fix commit .
