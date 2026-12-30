extends AnimatedSprite2D
## An enemy that walks back and forth around where it starts.

@export var speed: float = 30.0
@export var reach: float = 40.0

var start_x: float
var direction: float = 1.0


func _ready() -> void:
	start_x = position.x


func _process(delta: float) -> void:
	position.x += direction * speed * delta
	if absf(position.x - start_x) >= reach:
		direction = -signf(position.x - start_x)
