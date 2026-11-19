def paren_arm(node, env)
  if node.is_a?(Integer)
    node
  else
    (env[node])
  end
end
