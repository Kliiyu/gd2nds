extends Mover
## Bounces off the edges of the screen. A pauses and resumes it.

enum State { MOVING, PAUSED }

const SCREEN_SIZE := Vector2(256, 192)
const MARGIN := Vector2(8, 8)

var state := State.MOVING
var direction := Vector2(1, 1)
var bounces: int = 0


func _physics_process(_delta: float) -> void:
	if Input.is_action_just_pressed("ui_accept"):
		match state:
			State.MOVING:
				state = State.PAUSED
			State.PAUSED:
				state = State.MOVING


func velocity(delta: float) -> Vector2:
	if state == State.PAUSED:
		return Vector2.ZERO
	var next := position + direction * speed * delta
	if next.x < MARGIN.x or next.x > SCREEN_SIZE.x - MARGIN.x:
		direction.x = -direction.x
		bounces += 1
	if next.y < MARGIN.y or next.y > SCREEN_SIZE.y - MARGIN.y:
		direction.y = -direction.y
		bounces += 1
	return direction * speed * delta
