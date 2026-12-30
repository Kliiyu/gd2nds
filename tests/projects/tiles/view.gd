extends Camera2D
## Shows another part of the scene each time A is pressed.

var view: int = 0


func _ready() -> void:
	print("camera at ", position)


func _process(_delta: float) -> void:
	if Input.is_action_just_pressed("ui_accept"):
		view = (view + 1) % 6
		position = view_position(view)
		print("view ", view)


func view_position(index: int) -> Vector2:
	match index:
		1:
			return Vector2(20.3, 10.7)
		2:
			return Vector2(-90.0, -70.0)
		3:
			return Vector2(300.0, 200.0)
		4:
			return Vector2(43.5, 21.5)
		5:
			return Vector2(-1000.0, 0.0)
	return Vector2(128.0, 96.0)
