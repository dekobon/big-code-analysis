# Keep policy in the existing libraries

The [workspace](../architecture.md) separates syntax, analysis and independently built consumers.
We use modules within these crates to separate policy, execution and rendering. The caller that
knows the transport supplies its defaults and maps failures to that transport.

Splitting each responsibility into a package would require additional published interfaces and
release ordering. Moving published file helpers into the root library would require a reverse
dependency to keep the AST exports. Keep those entry points and isolate pure transformations
behind them. Reconsider extraction when a consumer needs a smaller dependency graph or when
module visibility cannot enforce a specific boundary.

Shared policy does not require identical inputs. For example, a threshold can read a native
measurement or a field in a Python dictionary. Requiring a complete serialized tree for both
would add conversion work and exclude partial inputs. Test the scalar meaning across both paths.
