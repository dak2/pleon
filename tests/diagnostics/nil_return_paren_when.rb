def paren_when(node, env)
  case node
  when Integer then node
  when String then (env[node])
  else 0
  end
end

# Names the defs above, so their errors stay errors.
[:paren_when].size
