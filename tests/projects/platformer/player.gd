extends Sprite2D
## The player: runs with the D-pad and jumps with A. There are no physics
## bodies on the DS yet, so the ground is a height, not the tiles.

const GRAVITY: float = 600.0

@export var speed: float = 90.0
@export var jump_speed: float = 270.0
@export var ground_y: float = 200.0
@export var level_width: float = 1024.0

var fall_speed: float = 0.0


func _process(delta: float) -> void:
	position.x += Input.get_axis("ui_left", "ui_right") * speed * delta
	position.x = clampf(position.x, 8.0, level_width - 8.0)

	if position.y >= ground_y and Input.is_action_just_pressed("ui_accept"):
		fall_speed = -jump_speed
	fall_speed += GRAVITY * delta
	position.y += fall_speed * delta
	if position.y >= ground_y:
		position.y = ground_y
		fall_speed = 0.0
