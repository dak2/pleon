def case_lookup(node, env)
  case node
  when Integer then node
  when String then env[node]
  else 0
  end
end

env = { "x" => 3 }
p case_lookup(1, env)
p case_lookup("x", env)
p case_lookup("y", env)
