def pick(flag)
  if flag
    [1]
  else
    []
  end
end

def other(flag)
  unless flag
    ([])
  else
    [2, 3]
  end
end

def early(flag)
  return [] if flag
  [4]
end

x = if pick(false).empty? then [] else [1] end #: Array[Integer]
y = if pick(true).empty? then [5] elsif false then [] else [] end #: Array[Integer]
puts pick(true)
puts pick(false).size
puts other(true)
puts other(false)
puts x.size
puts y
puts early(true).size
puts early(false)
