# Godot API dump

`extension_api.json` describes every built-in class, method, property,
operator and utility function in Godot. The GDScript type checker reads it to
know, for example, that `Sprite2D.position` is a `Vector2` and that
`Vector2 * float` gives a `Vector2`.

It is pinned to the Godot version gd2nds targets, **4.7.1-stable**, so a new
Godot release can't change how projects compile without a deliberate update.

To regenerate it, run `api/update.sh /path/to/godot`, or by hand:

```sh
godot --headless --dump-extension-api
mv extension_api.json api/
```

Check the `header` at the top of the file for the version it came from.
