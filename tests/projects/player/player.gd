extends Sprite2D
## The player: moves with the D-pad, runs while R is held, and stays on
## screen.

const MARGIN := Vector2(8, 8)
const SCREEN_SIZE := Vector2(256, 192)

@export var speed: float = 60.0
@export var run_speed: float = 120.0

@onready var shadow: Sprite2D = $Shadow

var steps: int = 0


func _ready() -> void:
	print("player ready at ", position)


func _process(delta: float) -> void:
	var direction := Input.get_vector("ui_left", "ui_right", "ui_up", "ui_down")
	if direction != Vector2.ZERO:
		steps += 1
	position += direction * current_speed() * delta
	position = position.clamp(MARGIN, SCREEN_SIZE - MARGIN)
	shadow.visible = direction == Vector2.ZERO


func current_speed() -> float:
	if Input.is_action_pressed("run"):
		return run_speed
	return speed
