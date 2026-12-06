a = 1
b = 2
p a <=> b, b <=> a, a <=> a
big = 2**70
p big <=> big, big <=> big + 1, big + 1 <=> big, big <=> a, a <=> big, -big <=> a, a <=> -big
top = 4611686018427387903
p top <=> top + 1, top + 1 <=> top, -top - 1 <=> -top - 2, -top - 2 <=> -top - 1
p (a <=> b) + 10, (b <=> a) * 3
c = a <=> b
case c
when -1 then puts "less"
when 0 then puts "equal"
else puts "greater"
end
w = [3, 1, 2]
p w.sort! { |x, y| y <=> x }
p w.sort! { |x, y| x <=> y }
p [1, 2, 3].map { |x| x <=> 2 }
