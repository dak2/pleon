def paren_arm(node, env)
  if node.is_a?(Integer)
    node
  else
    (env[node])
  end
end

# Names the defs above, so their errors stay errors.
[:paren_arm].size
