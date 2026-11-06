def peek_at(s, i)
  if i < s.length
    s[i]
  else
    ""
  end
end

def pick_at(a, i)
  i < 0 ? 0 : a[i]
end

def name_of(names, n)
  case n
  when 0 then "zero"
  when 1 then names[0]
  else
    unless n > 5
      "few"
    else
      names[n]
    end
  end
end

def early_at(a, i)
  return a[i] if i > 0
  -1
end

puts peek_at("ab", 1)
puts peek_at("ab", 5).length
puts pick_at([7, 8], 1)
puts pick_at([7, 8], -1)
names = ["one"]
puts name_of(names, 0)
puts name_of(names, 1)
puts name_of(names, 3)
puts early_at([4, 5], 1)
puts pick_at([7, 8], 3)
puts "after"
