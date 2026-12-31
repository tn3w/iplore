# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import os
from ipaddress import IPv4Address, IPv6Address
from typing import Any

from iplore.models import Answer

__version__: str

class DatabaseError(Exception): ...

class Database:
    def lookup(self, address: str | IPv4Address | IPv6Address) -> Answer: ...
    def about(self) -> dict[str, Any]: ...

def open(source: str | os.PathLike[str] | bytes | bytearray) -> Database: ...
