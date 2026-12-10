class_name Mover extends Sprite2D
## Base class for things that move. Each frame it asks the subclass how far
## to go with velocity(), moves by that much and adds up the distance.

@export var speed: float = 40.0

var distance: float = 0.0


func _process(delta: float) -> void:
	var step := velocity(delta)
	position += step
	distance += step.length()


## How far to move this frame. Subclasses override this.
func velocity(_delta: float) -> Vector2:
	return Vector2.ZERO
