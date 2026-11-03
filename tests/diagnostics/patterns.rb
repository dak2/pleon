n = 5
case n
in String then puts "s"
in _ then puts "?"
end
case n
in [a, b] then puts a
in _ then puts "?"
end
case n
in Integer | String => x then puts x
end
case n
in 1 | Integer => y then puts y
end
h = { "k" => 1 }
case h
in { k: 1 } then puts 1
in _ then puts 2
end
t = [1, "a"]
case t
in [a, b, c] then puts c
end
case n
in nil then puts "nil"
in _ then puts "?"
end
