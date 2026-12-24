"""Nodalix Package Manager.

The public Python API and the D-Bus API share one engine. Version 1 of the
D-Bus interface is ``os.nodalix.Nxpm1``. API 2 added ``ListCatalog`` and the
``nodalia`` source. API 3 added ``Preview``, ``UpgradeAll``, ``ListTransactions``,
``ListChanges``, ``Undo`` and the ``error_code`` of a transaction; nothing from API 1 or 2 was removed.
"""

API_VERSION = 3

__all__ = ["API_VERSION"]
