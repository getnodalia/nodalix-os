"""Nodalix Package Manager.

The public Python API and the D-Bus API share one engine. Version 1 of the
D-Bus interface is ``os.nodalix.Nxpm1``. API 2 added ``ListCatalog`` and the
``nodalia`` source. API 3 added ``Preview``, ``UpgradeAll``, ``ListTransactions``,
``ListChanges``, ``Undo`` and the ``error_code`` of a transaction. API 4 added ``CheckCatalog`` and the
``unpublished`` field of a package. Nothing from an earlier API was removed.
"""

API_VERSION = 4

__all__ = ["API_VERSION"]
