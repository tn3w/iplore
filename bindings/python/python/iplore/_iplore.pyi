# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import os
from typing import Any

from iplore.models import Answer

class DatabaseError(Exception): ...

class Database:
    def lookup(self, address: str) -> Answer: ...
    def about(self) -> dict[str, Any]: ...

def open(source: str | os.PathLike[str] | bytes | bytearray) -> Database: ...
