def key_down(player, b)
  player + b
end

def key_up(player, b)
  player * b
end

def key_event(type, player)
  send(type, player, 3)
end

puts key_event(:key_down, 2)
puts key_event(:key_up, 2)
puts send(:key_up, 4, 5)
