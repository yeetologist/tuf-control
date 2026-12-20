Access a pinned FA507UI keyboard LED or panel overdrive attribute. Only the
managed controller may write. A successful RGB command has no color readback.

# Errors

Fails on unexpected paths, missing metadata, active LED triggers, unsupported
values, competing changes or I/O errors. A failed write may have taken effect.
