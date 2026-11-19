def open_lookup(node, env)
  case node
  when Integer then node
  when String then env[node]
  end
end

def in_lookup(node, env)
  case node
  in Integer then node
  in String then env[node]
  end
end

env = { "x" => 3 }
p open_lookup(1, env)
p open_lookup("x", env)
p in_lookup(2, env)
p in_lookup("x", env)
p in_lookup("y", env)
