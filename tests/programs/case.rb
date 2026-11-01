def bucket(n)
  case n
  when 0
    "zero"
  when 1, 2, 3
    "small"
  when 10
    "ten"
  else
    "big"
  end
end

def signum(x)
  case
  when x < 0 then -1
  when x > 0 then 1
  else 0
  end
end

def color(name)
  case name
  when "red" then 1
  when "green", "blue" then 2
  end
end

def probe(v)
  puts "probe #{v}"
  v
end

[0, 2, 3, 10, 42].each { |n| puts bucket(n) }
puts signum(-5)
puts signum(0)
puts signum(7)
puts color("blue")
puts color("red")
puts color("pink").nil?
case 2.0
when 1 then puts "one"
when 2 then puts "two as float"
end
case 3
when probe(1), probe(3), probe(5)
  puts "matched"
end
label = case "x"
        when "y" then "why"
        else "other"
        end
puts label
case 1
when 1.0 then puts "int is float"
end
x = 1
case x
when 2.0, 1 then puts "mixed"
end
case 2.5
when 2.5 then puts "float is float"
end

def nested(a, b)
  case a
  when 1
    case b
    when 1 then "one one"
    else "one other"
    end
  else
    "other"
  end
end
puts nested(1, 1)
puts nested(1, 2)
puts nested(2, 1)

def first_hit(n)
  case n
  when 1 then return "early"
  end
  "late"
end
puts first_hit(1)
puts first_hit(2)

i = 0
while i < 10
  i += 1
  case i
  when 3 then break
  end
end
puts i
