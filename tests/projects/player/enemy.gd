extends AnimatedSprite2D
## An enemy that bobs up and down on the spot.

@export var height: float = 6.0
@export var bobs_per_second: float = 0.5

var time: float = 0.0
var base_y: float


func _ready() -> void:
	base_y = position.y


func _process(delta: float) -> void:
	time += delta
	position.y = base_y + sin(time * bobs_per_second * TAU) * height
