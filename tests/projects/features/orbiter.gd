extends Mover
## Circles the %Centre node at a fixed radius.

@export var radius: float = 32.0

@onready var centre: Node2D = %Centre

var angle: float = 0.0


func _ready() -> void:
	position = centre.position + Vector2(radius, 0)


func velocity(delta: float) -> Vector2:
	angle = wrapf(angle + speed / radius * delta, 0.0, TAU)
	var target := centre.position + Vector2(radius, 0).rotated(angle)
	return target - position
