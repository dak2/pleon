class PatShape
  def area
    0
  end
end

class PatSquare < PatShape
  def initialize(side)
    @side = side
  end

  def area
    @side * @side
  end
end

class PatCircle < PatShape
  def initialize(r)
    @r = r
  end

  def area
    3 * @r * @r
  end
end

def pat_describe(x)
  case x
  in Integer => n if n < 0 then "negative #{n}"
  in 0 then "zero"
  in 1..9 then "digit"
  in Integer then "big"
  in "" then "empty"
  in String => s then "string #{s}"
  in nil then "nothing"
  end
end

def pat_point(n)
  [n, n * 2]
end

def pat_kind(s)
  case s
  in PatSquare then "square #{s.area}"
  in PatCircle then "circle #{s.area}"
  in PatShape then "shape"
  end
end

puts pat_describe(-3)
puts pat_describe(0)
puts pat_describe(7)
puts pat_describe(42)
puts pat_describe("")
puts pat_describe("hi")
puts pat_describe(nil)

puts pat_kind(PatSquare.new(3))
puts pat_kind(PatCircle.new(2))
puts pat_kind(PatShape.new)

case pat_point(4)
in [x, y]
  puts x + y
end

case pat_point(5)
in [5, y] then puts "five #{y}"
in [_, _] then puts "other"
end

case pat_point(6)
in [first, *rest]
  puts first
  p rest
end

xs = [1, 2, 3, 4]
case xs
in [] then puts "none"
in [only] then puts "one #{only}"
in [a, b] then puts "two"
in [a, *mid, z]
  puts a + z
  p mid
end

case [7]
in [Integer => seven] then puts seven
in _ then puts "?"
end

config = { name: "pleon", level: 3 } #: Hash[Symbol, String | Integer]
case config
in { name: String => name, level: Integer => level }
  puts "#{name} #{level}"
end

opts = { verbose: 1 } #: Hash[Symbol, Integer]
case opts
in { verbose: 0 } then puts "quiet"
in { verbose: } then puts "verbose #{verbose}"
end
case opts
in { verbose: 1, **nil } then puts "exactly verbose"
in {} then puts "empty"
in _ then puts "more"
end

sym = :b
case sym
in :a | :b then puts "a or b"
in Symbol then puts "symbol"
end

limit = 3
case 3
in ^limit then puts "at limit"
in _ then puts "not"
end
case 8
in ^(limit * 2) then puts "double"
in Integer => other then puts "other #{other}"
end

flag = true
case flag
in true then puts "yes"
in false then puts "no"
end

m1 = (5 in Integer)
puts m1
m2 = (config[:missing] in Integer | String)
puts m2
m3 = ([1, "a"] in [Integer, String])
puts m3

pat_point(9) => [px, py]
puts px * py
{ k: 2 } => { k: }
puts k

r = case 4
    in Integer => q unless q > 10 then q * 10
    in _ then 0
    end
puts r

mixed_pts = [[1, "x"], 5] #: Array[[Integer, String] | Integer]
mixed_pts.each do |m|
  case m
  in [n, s] then puts "#{n}:#{s}"
  in Integer then puts "int #{m}"
  end
end

flag_pin = true
[true, false].each do |b|
  case b
  in ^flag_pin then puts "same"
  in _ then puts "diff"
  end
end
[true, false].each do |b|
  case b
  in ^(!flag_pin) then puts "same"
  in _ then puts "diff"
  end
end

under = [1, 2, 3]
case under
in [_first, *_rest]
  puts _first
  p _rest
end
case 7
in 1 | _y then puts "one"
in Integer then puts "other"
end

pair = [1, "a"]
case pair
in Array then puts "arr"
end
mixed_arr = [[1, "x"], 5] #: Array[[Integer, String] | Integer]
mixed_arr.each do |m|
  case m
  in Array then puts "tuple"
  in Integer then puts "int"
  end
end
