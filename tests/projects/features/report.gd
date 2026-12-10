extends Node2D
## Prints a few sums once at start, then a line about the movers every
## second, so the bottom screen shows the scripts are running.

@onready var orbiter: Mover = $"../Orbiter"
@onready var bouncer: Mover = $"../Bouncer"

var frames: int = 0


func _ready() -> void:
	print("fib(20) = ", fib(20))
	print("odd numbers below 100 add up to ", odd_sum(100))
	print("collatz(27) takes ", collatz_steps(27), " steps")
	say_parity(7)
	say_parity(12)
	print("bouncer is a Mover: ", bouncer is Mover)


func _process(_delta: float) -> void:
	frames += 1
	if frames % 60 == 0:
		print("second ", frames / 60, ": orbiter went ", roundi(orbiter.distance), " px")


func fib(n: int) -> int:
	var a := 0
	var b := 1
	for i in range(n):
		var next := a + b
		a = b
		b = next
	return a


func odd_sum(limit: int) -> int:
	var total := 0
	for i in range(1, limit, 2):
		total += i
	return total


func collatz_steps(start: int) -> int:
	var n := start
	var steps := 0
	while n != 1:
		if n % 2 == 0:
			n /= 2
		else:
			n = 3 * n + 1
		steps += 1
	return steps


func say_parity(n: int) -> void:
	match n % 2:
		0:
			print(n, " is even")
		_:
			print(n, " is odd")
